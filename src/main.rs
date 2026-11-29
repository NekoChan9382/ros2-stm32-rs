#![no_std]
#![no_main]

extern crate alloc;

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::mem::MaybeUninit;
use cortex_m::interrupt::Mutex;
use defmt_rtt as _;
use embassy_executor::Spawner;
use embassy_stm32::{Peripherals, eth::PacketQueue};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embassy_time::Timer;
use embedded_alloc::LlffHeap;
use panic_probe as _;
use smoltcp::socket::udp::{RecvError, SendError};
use smoltcp::{iface::SocketStorage, time::Instant, wire::Ipv4Address};

mod dds;
mod peripherals;
mod udp_transport;

use peripherals::setup_ethernet;
use udp_transport::{
    DdsSocketKinds, MAX_PAYLOAD, SOCKET_COUNT, USER_UNICAST_PORT, UdpBuffer, setup_socket,
};

use dds::MessageWriter;
use dds::SharedTransportIo;

use crate::dds::TransportIo;

const IP_ADDRESS: Ipv4Address = Ipv4Address::new(10, 0, 0, 1);
const SRC_MAC: [u8; 6] = [0x00, 0x00, 0xDE, 0xAD, 0xBE, 0xEF];
const HEAP_SIZE: usize = 64 * 1024;

static DDS_RX: Channel<CriticalSectionRawMutex, Vec<u8>, 4> = Channel::new();

#[global_allocator]
static HEAP: LlffHeap = LlffHeap::empty();

#[repr(C, align(8))]
struct HeapMemory([MaybeUninit<u8>; HEAP_SIZE]);

static mut HEAP_MEMORY: HeapMemory = HeapMemory([MaybeUninit::uninit(); HEAP_SIZE]);

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    defmt::info!("Boot: entered main");
    unsafe { HEAP.init((&raw mut HEAP_MEMORY).cast::<u8>() as usize, HEAP_SIZE) }

    let io: SharedTransportIo = Arc::new(Mutex::new(RefCell::new(TransportIo::new())));
    let peripherals = peripherals::init();
    spawner.spawn(network_task(peripherals, Arc::clone(&io)).unwrap());
    spawner.spawn(dds_rx_task(io).unwrap());
}

#[embassy_executor::task]
async fn network_task(peripherals: Peripherals, io: SharedTransportIo) {
    let mut packet_queue = PacketQueue::new();
    let mut buffers = core::array::from_fn(|_| UdpBuffer::new());
    let mut storage = [SocketStorage::EMPTY; SOCKET_COUNT];

    let mut ethernet = setup_ethernet(peripherals, &mut packet_queue, SRC_MAC);
    let mut transport = setup_socket(
        &mut ethernet,
        &mut buffers,
        &mut storage,
        IP_ADDRESS,
        SRC_MAC,
    );

    let mut writer = MessageWriter::new(Arc::clone(&io));

    let socket_kind = DdsSocketKinds::UserUnicast;
    defmt::info!("UDP listening at {}:{}", IP_ADDRESS, USER_UNICAST_PORT);

    let mut received_buf = [0u8; MAX_PAYLOAD];
    // 送信キューが満杯の場合も、次のpoll後に同じ返信を再試行する。
    let mut pending_tx = None;

    loop {
        let now = Instant::from_millis(embassy_time::Instant::now().as_millis() as i64);

        transport.poll(now, &mut ethernet);
        match transport.try_recv(&mut received_buf, &socket_kind) {
            Ok((len, _)) => {
                let packet = received_buf[..len].to_vec();
                if DDS_RX.try_send(packet).is_err() {
                    defmt::warn!("DDS RX queue is Full")
                }
            }
            Err(RecvError::Exhausted) => {}
            Err(RecvError::Truncated) => {
                defmt::warn!("DDS UDP Datagram truncated.")
            }
        }

        if pending_tx.is_none() {
            pending_tx = writer.dequeue_tx();
        }

        if let Some(req) = pending_tx.as_ref() {
            match transport.try_send(req.destination, req.payload(), &socket_kind) {
                Ok(()) => {
                    defmt::info!("UDP queued: {} bytes to {}", req.len, req.destination);
                    pending_tx = None;
                }
                Err(SendError::BufferFull) => {}
                Err(SendError::Unaddressable) => {
                    defmt::warn!("UDP dropped: invalid destination {}", &req.destination);
                    pending_tx = None;
                }
            }
        }
        Timer::after_millis(1).await;
    }
}

#[embassy_executor::task]
async fn dds_rx_task(io: SharedTransportIo) {
    loop {
        let packet = DDS_RX.receive().await;
        let receiver = cortex_m::interrupt::free(|cs| io.borrow(cs).borrow().receiver.clone());
        if let Some(receiver) = receiver {
            receiver.receive_message(packet).await;
        }
    }
}
