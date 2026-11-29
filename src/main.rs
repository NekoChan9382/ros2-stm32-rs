#![no_std]
#![no_main]

extern crate alloc;

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::mem::MaybeUninit;
use core::net::Ipv4Addr;
use cortex_m::interrupt::Mutex;
use defmt_rtt as _;
use embassy_executor::Spawner;
use embassy_net::{
    Config, ConfigV4, Ipv4Cidr, Runner, Stack, StackResources, StaticConfigV4,
    udp::{PacketMetadata, UdpSocket},
};
use embassy_stm32::{Peripherals, eth::PacketQueue};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embassy_time::Timer;
use embedded_alloc::LlffHeap;
use panic_probe as _;
use static_cell::StaticCell;

// mod dds;
mod peripherals;
mod udp_transport;

use peripherals::{EthDevice, setup_ethernet};
use udp_transport::{DdsSockets, SOCKET_COUNT, UdpBuffer, setup_socket};

// use dds::MessageWriter;
// use dds::SharedTransportIo;

// use crate::dds::TransportIo;

const IP_ADDRESS: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 1);
const SRC_MAC: [u8; 6] = [0x00, 0x00, 0xDE, 0xAD, 0xBE, 0xEF];
const SEED: u64 = 0x1234_5678;

const HEAP_SIZE: usize = 64 * 1024;

static DDS_RX: Channel<CriticalSectionRawMutex, Vec<u8>, 4> = Channel::new();
static ETH_QUEUE: StaticCell<PacketQueue<4, 4>> = StaticCell::new();
static NET_RESOURCES: StaticCell<StackResources<SOCKET_COUNT>> = StaticCell::new();

#[global_allocator]
static HEAP: LlffHeap = LlffHeap::empty();

#[repr(C, align(8))]
struct HeapMemory([MaybeUninit<u8>; HEAP_SIZE]);

static mut HEAP_MEMORY: HeapMemory = HeapMemory([MaybeUninit::uninit(); HEAP_SIZE]);

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    defmt::info!("Boot: entered main");
    unsafe { HEAP.init((&raw mut HEAP_MEMORY).cast::<u8>() as usize, HEAP_SIZE) }

    //let io: SharedTransportIo = Arc::new(Mutex::new(RefCell::new(TransportIo::new())));
    let peripherals = peripherals::init();
    let ethernet = setup_ethernet(peripherals, ETH_QUEUE.init_with(PacketQueue::new), SRC_MAC);
    let config = Config::ipv4_static(StaticConfigV4 {
        address: Ipv4Cidr::new(IP_ADDRESS, 24),
        gateway: None,
        dns_servers: Default::default(),
    });
    let (stack, runner) = embassy_net::new(
        ethernet,
        config,
        NET_RESOURCES.init_with(StackResources::new),
        SEED,
    );
    spawner.spawn(network_task(runner).unwrap());
    spawner.spawn(udp_echo_task(stack).unwrap());
}

#[embassy_executor::task]
async fn network_task(mut runner: Runner<'static, EthDevice<'static>>) {
    runner.run().await;
}

#[embassy_executor::task]
async fn udp_echo_task(stack: Stack<'static>) {
    stack.wait_link_up().await;
    stack.wait_config_up().await;
    let mut buffers = [UdpBuffer::new(); SOCKET_COUNT];
    let sockets = setup_socket(stack, &mut buffers);

    defmt::info!("UDP Echo Listening");

    let mut packet = [0u8; 512];
    loop {
        match sockets.user_unicast.recv_from(&mut packet).await {
            Ok((len, peer)) => {
                if let Err(err) = sockets
                    .user_unicast
                    .send_to(&packet[..len], peer.endpoint)
                    .await
                {
                    defmt::warn!("UDP Send failed: {:?}", err);
                }
            }
            Err(err) => defmt::warn!("UDP Receive failed: {:?}", err),
        }
    }
}
