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

pub struct UdpTransport<'a> {
    handle: SocketHandle,
    interface: Interface,
    sockets: SocketSet<'a>,
}

impl<'a> UdpTransport<'a> {
    pub fn new(handle: SocketHandle, interface: Interface, sockets: SocketSet<'a>) -> Self {
        Self {
            handle,
            interface,
            sockets,
        }
    }
    pub fn try_send(&mut self, destination: IpEndpoint, payload: &[u8]) -> Result<(), SendError> {
        self.sockets
            .get_mut::<Socket>(self.handle)
            .send_slice(payload, destination)
    }

    pub fn try_recv(&mut self, buffer: &mut [u8]) -> Result<(usize, IpEndpoint), RecvError> {
        let (len, metadata) = self
            .sockets
            .get_mut::<Socket>(self.handle)
            .recv_slice(buffer)?;

        Ok((len, metadata.endpoint))
    }
    pub fn poll(&mut self, now: Instant, dma: &mut EthernetDMA<'_, '_>) {
        self.interface.poll(now, dma, &mut self.sockets);
    }
}

pub fn setup_socket<'a>(
    eth_dma: &mut EthernetDMA<'_, '_>,
    storage: &'a mut [SocketStorage<'a>],
    rx_meta: &'a mut [PacketMetadata],
    tx_meta: &'a mut [PacketMetadata],
    rx_data: &'a mut [u8],
    tx_data: &'a mut [u8],
    addr: Ipv4Address,
    port: u16,
    mac: [u8; 6],
) -> UdpTransport<'a> {
    let mut socket = Socket::new(
        PacketBuffer::new(rx_meta, rx_data),
        PacketBuffer::new(tx_meta, tx_data),
    );
    let mac = EthernetAddress(mac);
    let mut config = Config::new(mac.into());
    config.random_seed = 0x1234_5678; // 初期確認用

    let mut iface = Interface::new(config, eth_dma, Instant::ZERO);

    iface.update_ip_addrs(|addrs| {
        addrs.push(IpCidr::Ipv4(Ipv4Cidr::new(addr, 24))).unwrap();
    });
    socket.bind((addr, port)).unwrap();

    let mut sockets = SocketSet::new(storage);
    let handle = sockets.add(socket);

    UdpTransport::new(handle, iface, sockets)
}
