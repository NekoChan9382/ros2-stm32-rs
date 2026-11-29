extern crate alloc;

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use core::cell::RefCell;
use cortex_m::interrupt::Mutex;
use dust_dds::transport::interface::{
    RtpsTransportParticipant, TransportDataReceiver, TransportParticipantFactory, WriteMessage,
};
use dust_dds::transport::types::{LOCATOR_KIND_UDP_V4, Locator};
use heapless::spsc::Queue;
use smoltcp::wire::{IpEndpoint, Ipv4Address};

const MAX_DATAGRAM: usize = 1472; // 初期設計値。RTPSの設定と合わせて決める
const TX_QUEUE_LEN: usize = 4;

pub struct TxRequest {
    pub destination: IpEndpoint,
    pub len: usize,
    payload: [u8; MAX_DATAGRAM],
}

impl TxRequest {
    fn new(destination: IpEndpoint, payload: &[u8]) -> Option<Self> {
        if payload.len() > MAX_DATAGRAM {
            return None;
        }
        let mut req = Self {
            destination: destination,
            len: payload.len(),
            payload: [0; MAX_DATAGRAM],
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

pub struct MessageWriter {
    buffer: [u8; 512],
    io: SharedTransportIo,
    err_count: u16,
}

impl WriteMessage for MessageWriter {
    fn write_buffer_mut(&mut self) -> &mut [u8] {
        &mut self.buffer[..]
    }
    fn write_message(&mut self, len: usize, locators: &[Locator]) {
        if len > 512 {
            defmt::warn!("out of range");
            return;
        }
        let payload = &self.buffer[..len];
        for locator in locators {
            let Some(dest) = locator_to_endpoint(locator) else {
                continue;
            };
            let Some(req) = TxRequest::new(dest, payload) else {
                continue;
            };
            let res =
                cortex_m::interrupt::free(|cs| self.io.borrow(cs).borrow_mut().tx.enqueue(req));
            if res.is_err() {
                self.err_count += 1;
            }
        }
    }
}
impl MessageWriter {
    pub fn new(io: SharedTransportIo) -> Self {
        Self {
            buffer: [0; 512],
            io: io,
            err_count: 0,
        }
    }
    pub fn dequeue_tx(&mut self) -> Option<TxRequest> {
        cortex_m::interrupt::free(|cs| self.io.borrow(cs).borrow_mut().tx.dequeue())
    }
    pub fn write(&mut self, len: usize, locators: &[Locator]) {
        self.write_message(len, locators)
    }
    pub fn buffer_mut(&mut self) -> &mut [u8] {
        self.write_buffer_mut()
    }
}

pub struct UdpParticipantFactory {
    ip: Ipv4Address,
    io: SharedTransportIo,
}

impl TransportParticipantFactory for UdpParticipantFactory {
    fn create_participant(
        &self,
        domain_id: i32,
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
                Ipv4Address::new(239, 255, 0, 1),
                7400,
            )],

            default_multicast_locator_list: vec![],

            // 初期値。送信バッファにはRTPSヘッダ分の余裕も必要。
            fragment_size: 1024,
        }
    }
}

fn locator_to_endpoint(locator: &Locator) -> Option<IpEndpoint> {
    if locator.kind() != LOCATOR_KIND_UDP_V4 {
        return None;
    }

    let port = u16::try_from(locator.port()).ok()?;
    if port == 0 {
        return None;
    }

    let addr = locator.address();
    let ip = Ipv4Address::new(addr[12], addr[13], addr[14], addr[15]);
    if ip == Ipv4Address::UNSPECIFIED {
        return None;
    }
    Some(IpEndpoint::new(ip.into(), port))
}
fn ip_to_locator(ip: Ipv4Address, port: u32) -> Locator {
    let mut addr = [0u8; 16];
    addr.copy_from_slice(&ip.octets());
    Locator::new(LOCATOR_KIND_UDP_V4, port, addr)
}
