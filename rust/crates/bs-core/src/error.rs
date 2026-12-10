use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("invalid or empty string file")]
    InvalidStringFile,
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, Error>;
