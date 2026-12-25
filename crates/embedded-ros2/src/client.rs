use alloc::sync::Arc;
use dust_dds::{
    dds_async::{
        configuration::DustDdsConfiguration, domain_participant::DomainParticipantAsync,
        domain_participant_factory::DomainParticipantFactoryAsync,
        domain_participant_listener::DomainParticipantListener, topic_listener::TopicListener,
    },
    infrastructure::{
        error::DdsError,
        qos::{DomainParticipantQos, QosKind, TopicQos},
        status::StatusKind,
    },
};
use embassy_executor::Spawner;
use embassy_net::Stack;
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};

use core::{cell::RefCell, net::Ipv4Addr};

use crate::{
    dds::{
        io::{SharedTransportIo, TransportIo, UdpParticipantFactory},
        message::RosMessage,
        runtime::EmbassyDdsRuntime,
        topic::Topic,
    },
    udp_transport::{DdsSocketBuffers, dds_rx_task, network_task},
};
use cortex_m::interrupt::Mutex;

pub struct Client {
    participant: DomainParticipantAsync,
}

pub struct Config<'a, L = ()>
where
    L: DomainParticipantListener + Send + 'static,
{
    pub ip_address: Ipv4Addr,
    pub app_id: [u8; 4],
    pub host_id: [u8; 4],
    pub domain_id: i32,
    pub qos: QosKind<DomainParticipantQos>,
    a_listener: Option<L>,
    mask: &'a [StatusKind],
}

static SOCKET_READY: Signal<CriticalSectionRawMutex, ()> = Signal::new();

impl Client {
    pub async fn spawn(
        stack: Stack<'static>,
        spawner: Spawner,
        config: Config<'_>,
        buffers: &'static mut DdsSocketBuffers,
    ) -> Result<Self, DdsError> {
        let io: SharedTransportIo = Arc::new(Mutex::new(RefCell::new(TransportIo::new())));
        spawner.spawn(network_task(stack, &SOCKET_READY, Arc::clone(&io), buffers).unwrap());

        // Wait until socket is ready
        SOCKET_READY.wait().await;

        let factory = UdpParticipantFactory::new(config.ip_address, Arc::clone(&io));
        let runtime = EmbassyDdsRuntime::new(spawner.make_send());
        let dds_config = DustDdsConfiguration::default();
        let domain = DomainParticipantFactoryAsync::new(
            runtime,
            config.app_id,
            config.host_id,
            factory,
            dds_config,
        );
        let participant = domain
            .create_participant(config.domain_id, config.qos, config.a_listener, config.mask)
            .await?;
        spawner.spawn(dds_rx_task(Arc::clone(&io)).unwrap());
        Ok(Self { participant })
    }

    pub async fn create_topic<T: RosMessage>(
        &self,
        topic_name: &str,
        qos: QosKind<TopicQos>,
        a_listener: Option<impl TopicListener + Send + 'static>,
        mask: &[StatusKind],
    ) -> Result<Topic<T>, DdsError> {
        let type_name = T::dds_type_name()?;
        let topic = self
            .participant
            .create_topic::<T>(topic_name, &type_name, qos, a_listener, mask)
            .await?;
        Ok(Topic::<T>::new(topic))
    }
}
