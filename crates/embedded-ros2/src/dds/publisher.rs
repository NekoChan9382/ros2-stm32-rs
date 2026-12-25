use dust_dds::dds_async::data_writer::DataWriterAsync;

pub struct Publisher<T> {
    inner: DataWriterAsync<T>,
}

impl<T> Publisher<T> {
    pub fn new(inner: DataWriterAsync<T>) -> Self {
        Self { inner }
    }
}
