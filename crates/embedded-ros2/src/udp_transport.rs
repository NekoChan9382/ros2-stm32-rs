use core::net::Ipv4Addr;

use alloc::collections::VecDeque;
use embassy_futures::join;
use embassy_net::{
    IpEndpoint, Stack,
    udp::{BindError, PacketMetadata, RecvError, UdpSocket},
};
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel, signal::Signal,
};

use crate::dds::io::{SharedTransportIo, next_tx};

pub const MAX_PAYLOAD: usize = 1472;
pub const DISCOVERY_UNICAST_RX_SIZE: usize = 8 * 1024;
const PACKET_COUNT: usize = 4;
const DEFAULT_BUFFER_SIZE: usize = MAX_PAYLOAD * PACKET_COUNT;
pub const SOCKET_COUNT: usize = 3;

const DISCOVERY_MULTICAST_PORT: u16 = 7400;
const DISCOVERY_UNICAST_PORT: u16 = 7410;
const USER_UNICAST_PORT: u16 = 7411;

static DDS_RX: Channel<CriticalSectionRawMutex, VecDeque<u8>, 4> = Channel::new();

struct UdpBuffer<const RX_SIZE: usize> {
    rx_meta: [PacketMetadata; PACKET_COUNT],
    tx_meta: [PacketMetadata; PACKET_COUNT],
    rx_data: [u8; RX_SIZE],
    tx_data: [u8; DEFAULT_BUFFER_SIZE],
}

impl<const RX_SIZE: usize> UdpBuffer<RX_SIZE> {
    const fn new() -> Self {
        Self {
            rx_meta: [PacketMetadata::EMPTY; PACKET_COUNT],
            tx_meta: [PacketMetadata::EMPTY; PACKET_COUNT],
            rx_data: [0; RX_SIZE],
            tx_data: [0; DEFAULT_BUFFER_SIZE],
        }
    }
}

pub struct DdsSocketBuffers {
    discovery_multicast: UdpBuffer<DEFAULT_BUFFER_SIZE>,
    discovery_unicast: UdpBuffer<DISCOVERY_UNICAST_RX_SIZE>,
    user_unicast: UdpBuffer<DEFAULT_BUFFER_SIZE>,
}

impl DdsSocketBuffers {
    pub const fn new() -> Self {
        Self {
            discovery_multicast: UdpBuffer::new(),
            discovery_unicast: UdpBuffer::new(),
            user_unicast: UdpBuffer::new(),
        }
    }
}

pub struct DdsSockets<'a> {
    pub discovery_multicast: UdpSocket<'a>,
    pub discovery_unicast: UdpSocket<'a>,
    pub user_unicast: UdpSocket<'a>,
}

pub fn setup_socket<'a>(stack: Stack<'a>, buffers: &'a mut DdsSocketBuffers) -> DdsSockets<'a> {
    let dm = open_socket(
        stack,
        DISCOVERY_MULTICAST_PORT,
        &mut buffers.discovery_multicast,
    )
    .unwrap();
    let du = open_socket(
        stack,
        DISCOVERY_UNICAST_PORT,
        &mut buffers.discovery_unicast,
    )
    .unwrap();
    let uu = open_socket(stack, USER_UNICAST_PORT, &mut buffers.user_unicast).unwrap();
    stack
        .join_multicast_group(Ipv4Addr::new(239, 255, 0, 1))
        .unwrap();

    DdsSockets {
        discovery_multicast: dm,
        discovery_unicast: du,
        user_unicast: uu,
    }
}

fn open_socket<'a, const RX_SIZE: usize>(
    stack: Stack<'a>,
    port: u16,
    buffer: &'a mut UdpBuffer<RX_SIZE>,
) -> Result<UdpSocket<'a>, BindError> {
    let mut socket = UdpSocket::new(
        stack,
        &mut buffer.rx_meta,
        &mut buffer.rx_data,
        &mut buffer.tx_meta,
        &mut buffer.tx_data,
    );
    socket.bind(port)?;
    Ok(socket)
}

#[embassy_executor::task]
pub(crate) async fn network_task(
    stack: Stack<'static>,
    signal: &'static Signal<CriticalSectionRawMutex, ()>,
    io: SharedTransportIo,
    buffers: &'static mut DdsSocketBuffers,
) {
    stack.wait_link_up().await;
    stack.wait_config_up().await;
    let sockets = setup_socket(stack, buffers);
    signal.signal(());

    info!("DDS UDP sockets ready");

    join::join4(
        forward_udp_rx::<MAX_PAYLOAD>(&sockets.discovery_multicast),
        forward_udp_rx::<DISCOVERY_UNICAST_RX_SIZE>(&sockets.discovery_unicast),
        forward_udp_rx::<MAX_PAYLOAD>(&sockets.user_unicast),
        forward_udp_tx(&sockets.discovery_unicast, &io, stack),
    )
    .await;
}

#[embassy_executor::task]
pub(crate) async fn dds_rx_task(io: SharedTransportIo) {
    loop {
        let packet = DDS_RX.receive().await;
        let receiver = cortex_m::interrupt::free(|cs| io.borrow(cs).borrow_mut().receiver.clone());
        if let Some(receiver) = receiver {
            receiver.receive_message(packet.into()).await;
        }
    }
}

async fn forward_udp_tx(socket: &UdpSocket<'_>, io: &SharedTransportIo, stack: Stack<'_>) {
    let ipv4 = stack.config_v4().expect("DDS UDP requires IPv4");
    loop {
        let request = next_tx(io).await;
        let ip = request.destination.ip();
        let destination = IpEndpoint::from(request.destination);
        // smoltcp can keep an unroutable datagram at the head of the UDP send queue.
        if ipv4.gateway.is_none()
            && !ipv4.address.contains_addr(ip)
            && !ip.is_multicast()
            && !ip.is_broadcast()
        {
            debug!("DDS UDP destination {} has no IPv4 route", destination);
            continue;
        }

        if let Err(err) = socket.send_to(request.payload(), destination).await {
            warn!("DDS UDP send to {} failed: {:?}", destination, err);
        }
    }
}

async fn forward_udp_rx<const RX_SIZE: usize>(socket: &UdpSocket<'_>) {
    let local_port = socket.endpoint().port;
    let mut buf = [0u8; RX_SIZE];
    let mut largest_rx = MAX_PAYLOAD;
    loop {
        match socket.recv_from(&mut buf).await {
            Ok((len, peer)) => {
                if len > largest_rx {
                    info!(
                        "UDP RX port={} from={} len={}",
                        local_port, peer.endpoint, len
                    );
                    largest_rx = len;
                }
                let packet = buf[..len].to_vec();
                if DDS_RX.try_send(packet.into()).is_err() {
                    warn!("DDS RX queue full");
                }
            }
            Err(RecvError::Truncated) => {
                warn!("DDS UDP datagram truncated on port {}", local_port);
            }
        }
    }
}
