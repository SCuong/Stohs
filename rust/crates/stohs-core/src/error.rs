use thiserror::Error;

/// Unified error type for `stohs-core`.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[cfg(feature = "sqlite")]
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),

    #[error("PNG encoding/decoding error: {0}")]
    Png(String),

    #[error("Unable to decode image: {0}")]
    ImageDecode(String),

    #[error("JPEG codec error: {0}")]
    Jpeg(String),

    #[error("Invalid image dimensions {width}x{height}: {reason}")]
    InvalidImage {
        width: u32,
        height: u32,
        reason: &'static str,
    },

    #[error("Unsafe or invalid output path: {0}")]
    UnsafePath(String),

    #[error("Destination file already exists and policy is Cancel: {0}")]
    FileAlreadyExists(String),

    #[error("Invalid configuration value: {0}")]
    InvalidConfig(String),
}

pub type CoreResult<T> = Result<T, CoreError>;
