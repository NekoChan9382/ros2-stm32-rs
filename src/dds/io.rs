extern crate alloc;

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use core::cell::RefCell;
use core::net::{Ipv4Addr, SocketAddrV4};
use cortex_m::interrupt::Mutex;
use dust_dds::transport::interface::{
    RtpsTransportParticipant, TransportDataReceiver, TransportParticipantFactory, WriteMessage,
};
use dust_dds::transport::types::{LOCATOR_KIND_UDP_V4, Locator};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use heapless::spsc::Queue;

use crate::udp_transport::MAX_PAYLOAD;

const TX_QUEUE_LEN: usize = 4;
static DDS_TX_READY: Signal<CriticalSectionRawMutex, ()> = Signal::new();

pub struct TxRequest {
    pub destination: SocketAddrV4,
    pub len: usize,
    payload: [u8; MAX_PAYLOAD],
}

impl TxRequest {
    fn new(destination: SocketAddrV4, payload: &[u8]) -> Option<Self> {
        if payload.len() > MAX_PAYLOAD {
            return None;
        }
        let mut req = Self {
            destination: destination,
            len: payload.len(),
            payload: [0; MAX_PAYLOAD],
        };
        req.payload[..payload.len()].copy_from_slice(payload);
        Some(req)
    }
    pub fn payload(&self) -> &[u8] {
        &self.payload[..self.len]
    }
}

pub struct TransportIo {
    tx: Queue<TxRequest, TX_QUEUE_LEN>,
    pub receiver: Option<TransportDataReceiver>,
}
impl TransportIo {
    pub fn new() -> Self {
        Self {
            tx: Queue::new(),
            receiver: None,
        }
    }
}
pub type SharedTransportIo = Arc<Mutex<RefCell<TransportIo>>>;

pub async fn next_tx(io: &SharedTransportIo) -> TxRequest {
    loop {
        let request = cortex_m::interrupt::free(|cs| io.borrow(cs).borrow_mut().tx.dequeue());
        if let Some(request) = request {
            return request;
        }
        DDS_TX_READY.wait().await;
    }
}

pub struct MessageWriter {
    buffer: [u8; MAX_PAYLOAD],
    io: SharedTransportIo,
}

impl WriteMessage for MessageWriter {
    fn write_buffer_mut(&mut self) -> &mut [u8] {
        &mut self.buffer[..]
    }
    fn write_message(&mut self, len: usize, locators: &[Locator]) {
        let Some(payload) = self.buffer.get(..len) else {
            defmt::warn!("out of range");
            return;
        };
        for locator in locators {
            let Some(dest) = locator_to_endpoint(locator) else {
                continue;
            };
            let Some(req) = TxRequest::new(dest, payload) else {
                continue;
            };
            let res =
                cortex_m::interrupt::free(|cs| self.io.borrow(cs).borrow_mut().tx.enqueue(req));
            if res.is_ok() {
                DDS_TX_READY.signal(());
            } else {
                defmt::warn!("DDS TX queue full");
            }
        }
    }
}

impl MessageWriter {
    pub fn new(io: SharedTransportIo) -> Self {
        Self {
            buffer: [0; MAX_PAYLOAD],
            io,
        }
    }
    pub fn write(&mut self, len: usize, locators: &[Locator]) {
        self.write_message(len, locators);
    }
    pub fn buffer_mut(&mut self) -> &mut [u8] {
        self.write_buffer_mut()
    }
}

pub struct UdpParticipantFactory {
    ip: Ipv4Addr,
    io: SharedTransportIo,
}

impl UdpParticipantFactory {
    pub fn new(ip: Ipv4Addr, io: SharedTransportIo) -> Self {
        Self { ip, io }
    }
}

impl TransportParticipantFactory for UdpParticipantFactory {
    fn create_participant(
        &self,
        _domain_id: i32,
        data_receiver: TransportDataReceiver,
    ) -> RtpsTransportParticipant {
        cortex_m::interrupt::free(|cs| {
            let mut io = self.io.borrow(cs).borrow_mut();

            assert!(io.receiver.is_none(), "Only one participant supported");
            io.receiver = Some(data_receiver);
        });

        RtpsTransportParticipant {
            message_writer: Box::new(MessageWriter::new(self.io.clone())),

            default_unicast_locator_list: vec![ip_to_locator(self.ip, 7411)],

            metatraffic_unicast_locator_list: vec![ip_to_locator(self.ip, 7410)],

            metatraffic_multicast_locator_list: vec![ip_to_locator(
                Ipv4Addr::new(239, 255, 0, 1),
                7400,
            )],

            default_multicast_locator_list: vec![],

            // 初期値。送信バッファにはRTPSヘッダ分の余裕も必要。
            fragment_size: 1024,
        }
    }
}

fn locator_to_endpoint(locator: &Locator) -> Option<SocketAddrV4> {
    if locator.kind() != LOCATOR_KIND_UDP_V4 {
        return None;
    }

    let port = u16::try_from(locator.port()).ok()?;
    if port == 0 {
        return None;
    }

    let addr = locator.address();
    let ip = Ipv4Addr::new(addr[12], addr[13], addr[14], addr[15]);
    if ip == Ipv4Addr::UNSPECIFIED {
        return None;
    }
    Some(SocketAddrV4::new(ip.into(), port))
}
fn ip_to_locator(ip: Ipv4Addr, port: u32) -> Locator {
    let mut addr = [0u8; 16];
    addr[12..].copy_from_slice(&ip.octets());
    Locator::new(LOCATOR_KIND_UDP_V4, port, addr)
}
