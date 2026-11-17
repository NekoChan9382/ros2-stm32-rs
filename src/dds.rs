use dust_dds::transport::interface::WriteMessage;
use dust_dds::transport::types::{LOCATOR_KIND_UDP_V4, Locator};
use heapless::spsc::Queue;
use smoltcp::wire::IpEndpoint;

const MAX_DATAGRAM: usize = 1472; // 初期設計値。RTPSの設定と合わせて決める
const TX_QUEUE_LEN: usize = 4;

pub struct TxRequest {
    destination: IpEndpoint,
    len: usize,
    payload: [u8; MAX_DATAGRAM],
}

pub struct MessageWriter {
    buffer: [u8; 512],
    tx: Queue<TxRequest, TX_QUEUE_LEN>,
}

impl WriteMessage for MessageWriter {
    fn write_buffer_mut(&mut self) -> &mut [u8] {
        &mut self.buffer[..]
    }
    fn write_message(&mut self, len: usize, locators: &[Locator]) {
        let payload = &self.buffer[..len];
        for locator in locators {}
    }
}
