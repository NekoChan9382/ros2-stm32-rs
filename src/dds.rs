use dust_dds::transport::interface::WriteMessage;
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

pub struct MessageWriter {
    buffer: [u8; 512],
    tx: Queue<TxRequest, TX_QUEUE_LEN>,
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
            match self.tx.enqueue(req) {
                Ok(_) => {
                    continue;
                }
                Err(_) => {
                    self.err_count += 1;
                }
            }
        }
    }
}
impl MessageWriter {
    pub fn new() -> Self {
        Self {
            buffer: [0; 512],
            tx: Queue::new(),
            err_count: 0,
        }
    }
    pub fn dequeue_tx(&mut self) -> Option<TxRequest> {
        self.tx.dequeue()
    }
    pub fn write(&mut self, len: usize, locators: &[Locator]) {
        self.write_message(len, locators)
    }
    pub fn buffer_mut(&mut self) -> &mut [u8] {
        self.write_buffer_mut()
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
