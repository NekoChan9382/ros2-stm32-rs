use core::marker::PhantomData;

use dust_dds::{
    dds_async::{
        data_reader_listener::DataReaderListener, data_writer_listener::DataWriterListener,
        domain_participant::DomainParticipantAsync, topic::TopicAsync,
    },
    infrastructure::{
        error::DdsError,
        listener::NO_LISTENER,
        qos::{DataReaderQos, DataWriterQos, QosKind},
        status::{NO_STATUS, StatusKind},
    },
};

use crate::dds::{message::RosMessage, publisher::Publisher, subscriber::Subscriber};

pub struct Topic<T: RosMessage> {
    inner: TopicAsync,
    _marker: PhantomData<T>,
}

impl<T: RosMessage> Topic<T> {
    pub fn new(inner: TopicAsync) -> Self {
        Self {
            inner,
            _marker: PhantomData,
        }
    }
    pub async fn create_publisher(
        &self,
        participant: DomainParticipantAsync,
        qos: QosKind<DataWriterQos>,
        a_listener: Option<impl DataWriterListener<T> + Send + 'static>,
        mask: &[StatusKind],
    ) -> Result<Publisher<T>, DdsError> {
        let publisher = participant
            .create_publisher(QosKind::Default, NO_LISTENER, NO_STATUS)
            .await?;
        let writer = publisher
            .create_datawriter::<T>(&self.inner, qos, a_listener, mask)
            .await?;
        Ok(Publisher::<T>::new(writer))
    }
    pub async fn create_subscription(
        &self,
        participant: DomainParticipantAsync,
        qos: QosKind<DataReaderQos>,
        a_listener: Option<impl DataReaderListener<T> + Send + 'static>,
        mask: &[StatusKind],
    ) -> Result<Subscriber<T>, DdsError> {
        let subscriber = participant
            .create_subscriber(QosKind::Default, NO_LISTENER, NO_STATUS)
            .await?;
        let reader = subscriber
            .create_datareader::<T>(&self.inner, qos, a_listener, mask)
            .await?;
        Ok(Subscriber::<T>::new(reader))
    }
}
