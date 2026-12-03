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
use embassy_futures::join;
use embassy_net::udp::RecvError;
use embassy_net::udp::UdpSocket;
use embassy_net::{Config, IpEndpoint, Ipv4Cidr, Runner, Stack, StackResources, StaticConfigV4};
use embassy_stm32::eth::PacketQueue;
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel, signal::Signal,
};
use embedded_alloc::LlffHeap;
use panic_probe as _;
use static_cell::StaticCell;

mod dds;
mod peripherals;
mod udp_transport;

use peripherals::{EthDevice, setup_ethernet};
use udp_transport::{MAX_PAYLOAD, SOCKET_COUNT, UdpBuffer, setup_socket};

use crate::dds::io::{SharedTransportIo, TransportIo, UdpParticipantFactory, next_tx};
use crate::dds::runtime::EmbassyDdsRuntime;

const IP_ADDRESS: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 1);
const SRC_MAC: [u8; 6] = [0x00, 0x00, 0xDE, 0xAD, 0xBE, 0xEF];
const SEED: u64 = 0x1234_5678;

const APP_ID: [u8; 4] = [0, 0, 0, 1];
const HOST_ID: [u8; 4] = IP_ADDRESS.octets();

const HEAP_SIZE: usize = 64 * 1024;

static SOCKET_READY: Signal<CriticalSectionRawMutex, bool> = Signal::new();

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
    let io: SharedTransportIo = Arc::new(Mutex::new(RefCell::new(TransportIo::new())));
    spawner.spawn(net_runner_task(runner).unwrap());
    spawner.spawn(network_task(stack, &SOCKET_READY, Arc::clone(&io)).unwrap());

    // Wait until socket is ready
    SOCKET_READY.wait().await;

    let factory = UdpParticipantFactory::new(IP_ADDRESS, Arc::clone(&io));
    let runtime = EmbassyDdsRuntime::new(spawner.make_send());
    let config = DustDdsConfiguration::default();
    let domain = DomainParticipantFactoryAsync::new(runtime, APP_ID, HOST_ID, factory, config);
    let _participant = domain
        .create_participant(0, QosKind::Default, None::<NoListener>, &[])
        .await
        .expect("Participant initialization failed");
    defmt::info!("Participant initialized");

    spawner.spawn(dds_rx_task(Arc::clone(&io)).unwrap());
}

#[embassy_executor::task]
async fn dds_rx_task(io: SharedTransportIo) {
    loop {
        let packet = DDS_RX.receive().await;
        let receiver = cortex_m::interrupt::free(|cs| io.borrow(cs).borrow_mut().receiver.clone());
        if let Some(receiver) = receiver {
            receiver.receive_message(packet).await;
        }
    }
}

#[embassy_executor::task]
async fn net_runner_task(mut runner: Runner<'static, EthDevice<'static>>) {
    runner.run().await;
}

#[embassy_executor::task]
async fn network_task(
    stack: Stack<'static>,
    signal: &'static Signal<CriticalSectionRawMutex, bool>,
    io: SharedTransportIo,
) {
    stack.wait_link_up().await;
    stack.wait_config_up().await;
    let mut buffers = [UdpBuffer::new(); SOCKET_COUNT];
    let sockets = setup_socket(stack, &mut buffers);
    signal.signal(true);
    defmt::info!("DDS UDP sockets ready");

    join::join4(
        forward_udp_rx(&sockets.discovery_multicast),
        forward_udp_rx(&sockets.discovery_unicast),
        forward_udp_rx(&sockets.user_unicast),
        forward_udp_tx(&sockets.discovery_unicast, &io),
    )
    .await;
}

async fn forward_udp_tx(socket: &UdpSocket<'_>, io: &SharedTransportIo) {
    loop {
        let request = next_tx(io).await;
        let destination = IpEndpoint::from(request.destination);
        if let Err(err) = socket.send_to(request.payload(), destination).await {
            defmt::warn!("DDS UDP send to {} failed: {:?}", destination, err);
        }
    }
}

async fn forward_udp_rx(socket: &UdpSocket<'_>) {
    let local_port = socket.endpoint().port;
    let mut buf = [0u8; MAX_PAYLOAD];
    loop {
        match socket.recv_from(&mut buf).await {
            Ok((len, peer)) => {
                defmt::info!(
                    "UDP RX port={} from={} len={}",
                    local_port,
                    peer.endpoint,
                    len
                );
                let packet = buf[..len].to_vec();
                if DDS_RX.try_send(packet).is_err() {
                    defmt::warn!("DDS RX queue full");
                }
            }
            Err(RecvError::Truncated) => {
                defmt::warn!("DDS UDP datagram truncated on port {}", local_port);
            }
        }
    }
}
