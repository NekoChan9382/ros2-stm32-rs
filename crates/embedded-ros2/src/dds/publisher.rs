use dust_dds::dds_async::data_writer::DataWriterAsync;

use crate::dds::message::RosMessage;

pub struct Publisher<T: RosMessage> {
    inner: DataWriterAsync<T>,
}

impl<T: RosMessage> Publisher<T> {
    pub fn new(inner: DataWriterAsync<T>) -> Self {
        Self { inner }
    }
}
