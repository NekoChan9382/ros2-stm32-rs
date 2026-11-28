use smoltcp::socket::udp::{PacketBuffer, PacketMetadata};
use smoltcp::{
    iface::{Config, Interface, SocketHandle, SocketSet, SocketStorage},
    time::Instant,
    wire::{EthernetAddress, IpCidr, Ipv4Address, Ipv4Cidr},
};
use smoltcp::{
    socket::udp::{RecvError, SendError, Socket},
    wire::IpEndpoint,
};
use stm32_eth::dma::EthernetDMA;

pub const MAX_PAYLOAD: usize = 512;
pub const PACKET_COUNT: usize = 4;
pub const SOCKET_COUNT: usize = 3;
pub const USER_UNICAST_PORT: u16 = 7411;

pub struct UdpBuffer {
    rx_meta: [PacketMetadata; PACKET_COUNT],
    tx_meta: [PacketMetadata; PACKET_COUNT],
    rx_data: [u8; MAX_PAYLOAD * PACKET_COUNT],
    tx_data: [u8; MAX_PAYLOAD * PACKET_COUNT],
}

impl UdpBuffer {
    pub fn new() -> Self {
        Self {
            rx_meta: [PacketMetadata::EMPTY; PACKET_COUNT],
            tx_meta: [PacketMetadata::EMPTY; PACKET_COUNT],
            rx_data: [0; MAX_PAYLOAD * PACKET_COUNT],
            tx_data: [0; MAX_PAYLOAD * PACKET_COUNT],
        }
    }
}

struct DdsSocketHandles {
    discovery_unicast: SocketHandle,
    discovery_multicast: SocketHandle,
    user_unicast: SocketHandle,
}

#[derive(Clone, Copy)]
pub enum DdsSocketKinds {
    DiscoveryUnicast,
    DiscoveryMulticast,
    UserUnicast,
}

pub struct UdpTransport<'a> {
    handles: DdsSocketHandles,
    interface: Interface,
    sockets: SocketSet<'a>,
}

impl<'a> UdpTransport<'a> {
    fn new(handles: DdsSocketHandles, interface: Interface, sockets: SocketSet<'a>) -> Self {
        Self {
            handles,
            interface,
            sockets,
        }
    }

    fn handle_for(&self, kind: &DdsSocketKinds) -> SocketHandle {
        match kind {
            DdsSocketKinds::DiscoveryUnicast => self.handles.discovery_unicast,
            DdsSocketKinds::DiscoveryMulticast => self.handles.discovery_multicast,
            DdsSocketKinds::UserUnicast => self.handles.user_unicast,
        }
    }

    pub fn try_send(
        &mut self,
        destination: IpEndpoint,
        payload: &[u8],
        kind: &DdsSocketKinds,
    ) -> Result<(), SendError> {
        let handle = self.handle_for(kind);
        self.sockets
            .get_mut::<Socket>(handle)
            .send_slice(payload, destination)
    }

    pub fn try_recv(
        &mut self,
        buffer: &mut [u8],
        kind: &DdsSocketKinds,
    ) -> Result<(usize, IpEndpoint), RecvError> {
        let handle = self.handle_for(kind);
        let (len, metadata) = self.sockets.get_mut::<Socket>(handle).recv_slice(buffer)?;

        Ok((len, metadata.endpoint))
    }
    pub fn poll(&mut self, now: Instant, dma: &mut EthernetDMA<'_, '_>) {
        self.interface.poll(now, dma, &mut self.sockets);
    }
}

pub fn setup_socket<'a>(
    eth_dma: &mut EthernetDMA<'_, '_>,
    buffers: &'a mut [UdpBuffer; SOCKET_COUNT],
    storages: &'a mut [SocketStorage<'a>; SOCKET_COUNT],
    addr: Ipv4Address,
    mac: [u8; 6],
) -> UdpTransport<'a> {
    let mac = EthernetAddress(mac);
    let mut config = Config::new(mac.into());
    config.random_seed = 0x1234_5678; // 初期確認用

    let mut iface = Interface::new(config, eth_dma, Instant::ZERO);

    iface.update_ip_addrs(|addrs| {
        addrs.push(IpCidr::Ipv4(Ipv4Cidr::new(addr, 24))).unwrap();
    });

    let mut sockets = SocketSet::new(&mut storages[..]);
    let [discovery_unicast, discovery_multicast, user_unicast] = buffers;

    let handles = DdsSocketHandles {
        discovery_unicast: open_socket(&mut sockets, 7410, discovery_unicast),
        discovery_multicast: open_socket(&mut sockets, 7400, discovery_multicast),
        user_unicast: open_socket(&mut sockets, USER_UNICAST_PORT, user_unicast),
    };
    UdpTransport::new(handles, iface, sockets)
}

pub fn open_socket<'a>(
    sockets: &mut SocketSet<'a>,
    port: u16,
    buffer: &'a mut UdpBuffer,
) -> SocketHandle {
    let mut socket = Socket::new(
        PacketBuffer::new(&mut buffer.rx_meta[..], &mut buffer.rx_data[..]),
        PacketBuffer::new(&mut buffer.tx_meta[..], &mut buffer.tx_data[..]),
    );
    socket.bind(port).unwrap();
    sockets.add(socket)
}
