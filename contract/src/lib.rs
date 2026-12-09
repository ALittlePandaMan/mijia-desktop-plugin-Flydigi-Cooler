mod assets;
pub mod detail;
pub mod automation;
pub mod gatt;
pub mod local_http;
pub mod extensions;
pub mod package;
pub mod serial;
pub mod system;

pub use assets::MAX_IMAGE;

#[derive(Debug)]
pub struct Error {
    pub kind: &'static str,
    pub message: String,
}

impl Error {
    fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

fn invalid(message: &str) -> Error {
    Error::new("invalidInput", message)
}
