use dust_dds::dds_async::data_reader::DataReaderAsync;

pub struct Subscriber<T> {
    inner: DataReaderAsync<T>,
}

impl<T> Subscriber<T> {
    pub fn new(inner: DataReaderAsync<T>) -> Self {
        Self { inner }
    }
}
