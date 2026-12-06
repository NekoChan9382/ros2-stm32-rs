use core::net::Ipv4Addr;

use embassy_net::{
    Stack,
    udp::{BindError, PacketMetadata, UdpSocket},
};

pub const MAX_PAYLOAD: usize = 1472;
pub const DISCOVERY_UNICAST_RX_SIZE: usize = 8 * 1024;
const PACKET_COUNT: usize = 4;
const DEFAULT_BUFFER_SIZE: usize = MAX_PAYLOAD * PACKET_COUNT;
pub const SOCKET_COUNT: usize = 3;

const DISCOVERY_MULTICAST_PORT: u16 = 7400;
const DISCOVERY_UNICAST_PORT: u16 = 7410;
const USER_UNICAST_PORT: u16 = 7411;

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
