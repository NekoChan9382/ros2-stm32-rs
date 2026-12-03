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
use dust_dds::dds_async::configuration::DustDdsConfiguration;
use dust_dds::dds_async::domain_participant_factory::DomainParticipantFactoryAsync;
use dust_dds::dds_async::domain_participant_listener::DomainParticipantListener;
use dust_dds::infrastructure::qos::QosKind;
use embassy_executor::Spawner;
use embassy_net::udp::RecvError;
use embassy_net::{Config, Ipv4Cidr, Runner, Stack, StackResources, StaticConfigV4};
use embassy_stm32::eth::PacketQueue;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embedded_alloc::LlffHeap;
use panic_probe as _;
use static_cell::StaticCell;

mod dds;
mod peripherals;
mod udp_transport;

use peripherals::{EthDevice, setup_ethernet};
use udp_transport::{MAX_PAYLOAD, SOCKET_COUNT, UdpBuffer, setup_socket};

use dds::io::MessageWriter;
use dds::io::SharedTransportIo;

use crate::dds::io::{TransportIo, UdpParticipantFactory};
use crate::dds::runtime::EmbassyDdsRuntime;

const IP_ADDRESS: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 1);
const SRC_MAC: [u8; 6] = [0x00, 0x00, 0xDE, 0xAD, 0xBE, 0xEF];
const SEED: u64 = 0x1234_5678;

const APP_ID: [u8; 4] = [0, 0, 0, 1];
const HOST_ID: [u8; 4] = IP_ADDRESS.octets();

const HEAP_SIZE: usize = 64 * 1024;

static DDS_RX: Channel<CriticalSectionRawMutex, Vec<u8>, 4> = Channel::new();
static ETH_QUEUE: StaticCell<PacketQueue<4, 4>> = StaticCell::new();
static NET_RESOURCES: StaticCell<StackResources<SOCKET_COUNT>> = StaticCell::new();

#[global_allocator]
static HEAP: LlffHeap = LlffHeap::empty();

#[repr(C, align(8))]
struct HeapMemory([MaybeUninit<u8>; HEAP_SIZE]);

static mut HEAP_MEMORY: HeapMemory = HeapMemory([MaybeUninit::uninit(); HEAP_SIZE]);

struct NoListener;
impl DomainParticipantListener for NoListener {}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    defmt::info!("Boot: entered main");
    unsafe { HEAP.init((&raw mut HEAP_MEMORY).cast::<u8>() as usize, HEAP_SIZE) }

    let io: SharedTransportIo = Arc::new(Mutex::new(RefCell::new(TransportIo::new())));
    let factory = UdpParticipantFactory::new(IP_ADDRESS, io);
    let runtime = EmbassyDdsRuntime::new(spawner.make_send());
    let config = DustDdsConfiguration::default();
    let domain = DomainParticipantFactoryAsync::new(runtime, APP_ID, HOST_ID, factory, config);
    let participant = domain.create_participant(0, QosKind::Default, None::<NoListener>, &[]);
    defmt::info!("Participant initialized");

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
    spawner.spawn(dds_rx_task(runner).unwrap());
    spawner.spawn(network_task(stack).unwrap());
}

#[embassy_executor::task]
async fn dds_rx_task(mut runner: Runner<'static, EthDevice<'static>>) {
    runner.run().await;
}

#[embassy_executor::task]
async fn network_task(stack: Stack<'static>) {
    stack.wait_link_up().await;
    stack.wait_config_up().await;
    let mut buffers = [UdpBuffer::new(); SOCKET_COUNT];
    let sockets = setup_socket(stack, &mut buffers);
    defmt::info!("UDP Echo Listening");

    let mut received_buf = [0u8; MAX_PAYLOAD];
    loop {
        match sockets.user_unicast.recv_from(&mut received_buf).await {
            Ok((len, _peer)) => {
                let packet = received_buf[..len].to_vec();
                if DDS_RX.try_send(packet).is_err() {
                    defmt::warn!("DDS RX queue full");
                }
            }
            Err(RecvError::Truncated) => {
                defmt::warn!("DDS UDP datagram truncated");
            }
        }
    }
}
