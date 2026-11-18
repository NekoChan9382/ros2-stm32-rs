#![no_std]
#![no_main]

extern crate alloc;

use alloc::sync::Arc;
use core::cell::RefCell;
use core::mem::MaybeUninit;
use cortex_m::interrupt::Mutex;
use cortex_m_rt::{entry, exception};
use defmt_rtt as _;
use dust_dds::transport::types::{LOCATOR_KIND_UDP_V4, Locator};
use embedded_alloc::LlffHeap;
use panic_probe as _;
use smoltcp::socket::udp::{PacketMetadata, RecvError, SendError};
use smoltcp::wire::IpAddress;
use smoltcp::{iface::SocketStorage, time::Instant, wire::Ipv4Address};
use stm32_eth::dma::{RxRingEntry, TxRingEntry};

mod dds;
mod peripherals;
mod udp_transport;

use peripherals::setup_ethernet;
use udp_transport::{MAX_PAYLOAD, PACKET_COUNT, setup_socket};

use dds::MessageWriter;
use dds::SharedTransportIo;

use crate::dds::TransportIo;

const IP_ADDRESS: Ipv4Address = Ipv4Address::new(10, 0, 0, 1);
const SRC_MAC: [u8; 6] = [0x00, 0x00, 0xDE, 0xAD, 0xBE, 0xEF];
const UDP_PORT: u16 = 5000;
const HEAP_SIZE: usize = 64 * 1024;

static TIME: Mutex<RefCell<u64>> = Mutex::new(RefCell::new(0));

#[global_allocator]
static HEAP: LlffHeap = LlffHeap::empty();

#[repr(C, align(8))]
struct HeapMemory([MaybeUninit<u8>; HEAP_SIZE]);

static mut HEAP_MEMORY: HeapMemory = HeapMemory([MaybeUninit::uninit(); HEAP_SIZE]);

#[entry]
fn main() -> ! {
    defmt::info!("Boot: entered main");
    unsafe { HEAP.init((&raw mut HEAP_MEMORY).cast::<u8>() as usize, HEAP_SIZE) }
    // クロック、GPIO、Ethernet、smoltcpを初期化する
    let mut rx_ring: [RxRingEntry; 4] = Default::default();
    let mut tx_ring: [TxRingEntry; 4] = Default::default();
    let mut rx_meta = [PacketMetadata::EMPTY; PACKET_COUNT];
    let mut tx_meta = [PacketMetadata::EMPTY; PACKET_COUNT];
    let mut rx_data = [0u8; MAX_PAYLOAD * PACKET_COUNT];
    let mut tx_data = [0u8; MAX_PAYLOAD * PACKET_COUNT];
    let mut storage = [SocketStorage::EMPTY];

    let mut eth_dma = setup_ethernet(&mut rx_ring, &mut tx_ring);
    let mut transport = setup_socket(
        &mut eth_dma,
        &mut storage,
        &mut rx_meta,
        &mut tx_meta,
        &mut rx_data,
        &mut tx_data,
        IP_ADDRESS,
        UDP_PORT,
        SRC_MAC,
    );

    let io: SharedTransportIo = Arc::new(Mutex::new(RefCell::new(TransportIo::new())));
    let mut writer = MessageWriter::new(Arc::clone(&io));

    defmt::info!("UDP echo listening at {}:{}", IP_ADDRESS, UDP_PORT);

    let mut echo_buf = [0u8; MAX_PAYLOAD];
    // 送信キューが満杯の場合も、次のpoll後に同じ返信を再試行する。
    let mut pending_tx = None;

    loop {
        let time = cortex_m::interrupt::free(|cs| *TIME.borrow(cs).borrow());
        // ネットワーク処理
        let now = Instant::from_millis(time as i64);

        transport.poll(now, &mut eth_dma);

        match transport.try_recv(&mut echo_buf) {
            Ok((len, endpoint)) => {
                defmt::info!("UDP received: {} bytes from {}", len, endpoint);
                let IpAddress::Ipv4(ipv4) = endpoint.addr;
                let mut addr = [0u8; 16];
                addr[12..16].copy_from_slice(&ipv4.octets());
                let loc = Locator::new(LOCATOR_KIND_UDP_V4, endpoint.port.into(), addr);
                writer.buffer_mut().copy_from_slice(&echo_buf);
                writer.write(len, &[loc]);
            }
            Err(RecvError::Truncated) => {
                defmt::warn!("UDP packet dropped: payload exceeds {} bytes", MAX_PAYLOAD);
            }
            Err(RecvError::Exhausted) => {}
        }
        if pending_tx.is_none() {
            pending_tx = writer.dequeue_tx();
        }

        if let Some(req) = pending_tx.as_ref() {
            match transport.try_send(req.destination, req.payload()) {
                Ok(()) => {
                    defmt::info!("UDP echo queued: {} bytes to {}", req.len, req.destination);
                    pending_tx = None;
                }
                Err(SendError::BufferFull) => {}
                Err(SendError::Unaddressable) => {
                    defmt::warn!("UDP echo dropped: invalid destination {}", &req.destination);
                    pending_tx = None;
                }
            }
        }
    }
}

#[exception]
fn SysTick() {
    cortex_m::interrupt::free(|cs| *TIME.borrow(cs).borrow_mut() += 1);
}
