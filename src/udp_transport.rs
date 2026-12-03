use core::net::Ipv4Addr;

use embassy_net::{
    Stack,
    udp::{BindError, PacketMetadata, UdpSocket},
};

pub const MAX_PAYLOAD: usize = 1472;
const PACKET_COUNT: usize = 4;
pub const SOCKET_COUNT: usize = 3;

const DISCOVERY_MULTICAST_PORT: u16 = 7400;
const DISCOVERY_UNICAST_PORT: u16 = 7410;
const USER_UNICAST_PORT: u16 = 7411;

#[derive(Copy, Clone)]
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

pub struct DdsSockets<'a> {
    pub discovery_multicast: UdpSocket<'a>,
    pub discovery_unicast: UdpSocket<'a>,
    pub user_unicast: UdpSocket<'a>,
}

pub fn setup_socket<'a>(
    stack: Stack<'a>,
    buffers: &'a mut [UdpBuffer; SOCKET_COUNT],
) -> DdsSockets<'a> {
    let [discovery_multicast, discovery_unicast, user_unicast] = buffers;
    let dm = open_socket(stack, DISCOVERY_MULTICAST_PORT, discovery_multicast).unwrap();
    let du = open_socket(stack, DISCOVERY_UNICAST_PORT, discovery_unicast).unwrap();
    let uu = open_socket(stack, USER_UNICAST_PORT, user_unicast).unwrap();
    stack
        .join_multicast_group(Ipv4Addr::new(239, 255, 0, 1))
        .unwrap();

    DdsSockets {
        discovery_multicast: dm,
        discovery_unicast: du,
        user_unicast: uu,
    }
}

fn open_socket<'a>(
    stack: Stack<'a>,
    port: u16,
    buffer: &'a mut UdpBuffer,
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
