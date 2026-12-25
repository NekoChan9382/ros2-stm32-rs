use dust_dds::dds_async::data_reader::DataReaderAsync;

use crate::dds::message::RosMessage;

pub struct Subscriber<T: RosMessage> {
    inner: DataReaderAsync<T>,
}

impl<T: RosMessage> Subscriber<T> {
    pub fn new(inner: DataReaderAsync<T>) -> Self {
        Self { inner }
    }
}
