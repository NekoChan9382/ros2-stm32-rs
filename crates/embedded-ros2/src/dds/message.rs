use alloc::{format, string::String};
use dust_dds::{infrastructure::error::DdsError, xtypes::type_support::TypeSupport};

pub trait RosMessage: TypeSupport {
    const TYPE_NAME: &'static str;
    fn dds_type_name() -> Result<String, DdsError> {
        let (package, message) = Self::TYPE_NAME
            .split_once("/msg/")
            .ok_or(DdsError::BadParameter)?;

        let valid_package = package.starts_with(|c: char| c.is_ascii_lowercase())
            && package
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        let valid_message = message.starts_with(|c: char| c.is_ascii_uppercase())
            && message.bytes().all(|b| b.is_ascii_alphanumeric());

        if !valid_package || !valid_message {
            return Err(DdsError::BadParameter);
        }

        Ok(format!("{package}::msg::dds_::{message}_"))
    }
}
