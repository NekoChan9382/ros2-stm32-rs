#![no_std]
#![no_main]

use core::cell::RefCell;
use cortex_m::interrupt::Mutex;
use cortex_m_rt::{entry, exception};
use defmt_rtt as _;
use panic_probe as _;
use smoltcp::socket::udp::{PacketMetadata, RecvError, SendError};
use smoltcp::{iface::SocketStorage, time::Instant, wire::Ipv4Address};
use stm32_eth::dma::{RxRingEntry, TxRingEntry};

mod dds;
mod peripherals;
mod udp_transport;

use peripherals::setup_ethernet;
use udp_transport::{MAX_PAYLOAD, PACKET_COUNT, setup_socket};

const IP_ADDRESS: Ipv4Address = Ipv4Address::new(10, 0, 0, 1);
const SRC_MAC: [u8; 6] = [0x00, 0x00, 0xDE, 0xAD, 0xBE, 0xEF];
const UDP_PORT: u16 = 5000;

static TIME: Mutex<RefCell<u64>> = Mutex::new(RefCell::new(0));

#[entry]
fn main() -> ! {
    defmt::info!("Boot: entered main");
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

    defmt::info!("UDP echo listening at {}:{}", IP_ADDRESS, UDP_PORT);

    let mut echo_buf = [0u8; MAX_PAYLOAD];
    // 送信キューが満杯の場合も、次のpoll後に同じ返信を再試行する。
    let mut pending_echo = None;

    loop {
        let time = cortex_m::interrupt::free(|cs| *TIME.borrow(cs).borrow());
        // ネットワーク処理
        let now = Instant::from_millis(time as i64);

        transport.poll(now, &mut eth_dma);

        if pending_echo.is_none() {
            match transport.try_recv(&mut echo_buf) {
                Ok((len, endpoint)) => {
                    defmt::info!("UDP received: {} bytes from {}", len, endpoint);
                    pending_echo = Some((len, endpoint));
                }
                Err(RecvError::Truncated) => {
                    defmt::warn!("UDP packet dropped: payload exceeds {} bytes", MAX_PAYLOAD);
                }
                Err(RecvError::Exhausted) => {}
            }
        }

        if let Some((len, endpoint)) = pending_echo {
            match transport.try_send(endpoint, &echo_buf[..len]) {
                Ok(()) => {
                    defmt::info!("UDP echo queued: {} bytes to {}", len, endpoint);
                    pending_echo = None;
                }
                Err(SendError::BufferFull) => {}
                Err(SendError::Unaddressable) => {
                    defmt::warn!("UDP echo dropped: invalid destination {}", endpoint);
                    pending_echo = None;
                }
            }
        }
    }
}

#[exception]
fn SysTick() {
    cortex_m::interrupt::free(|cs| *TIME.borrow(cs).borrow_mut() += 1);
}
