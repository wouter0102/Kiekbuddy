use serde::Serialize;

/// All errors that can surface from the core. Serializable so the shell can
/// hand them to the UI without leaking internal details.
#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("exif error: {0}")]
    Exif(#[from] exif::Error),
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("no active drive plan")]
    NoActivePlan,
    #[error("year {0} is not in the drive plan")]
    YearNotInPlan(i32),
    #[error("the drive for these photos is not connected ({0})")]
    DriveMissing(String),
    #[error("the drive for these photos is full ({0})")]
    DriveFull(String),
    #[error("the card was removed or is not readable")]
    SourceUnavailable,
    #[error("wrong PIN")]
    WrongPin,
    #[error("PIN is locked for {0} seconds")]
    PinLocked(u64),
    #[error("PIN is not set")]
    PinNotSet,
    #[error("{0}")]
    Other(String),
}

pub type CoreResult<T> = Result<T, CoreError>;

/// Wire-friendly error for Tauri commands.
#[derive(Debug, Clone, Serialize)]
pub struct WireError {
    pub code: &'static str,
    pub message: String,
}

impl From<CoreError> for WireError {
    fn from(e: CoreError) -> Self {
        let code = match &e {
            CoreError::Db(_) => "db",
            CoreError::Io(_) => "io",
            CoreError::Exif(_) => "exif",
            CoreError::Image(_) => "image",
            CoreError::Serde(_) => "serde",
            CoreError::NotFound(_) => "not_found",
            CoreError::InvalidInput(_) => "invalid_input",
            CoreError::NoActivePlan => "no_active_plan",
            CoreError::YearNotInPlan(_) => "year_not_in_plan",
            CoreError::DriveMissing(_) => "drive_missing",
            CoreError::DriveFull(_) => "drive_full",
            CoreError::SourceUnavailable => "source_unavailable",
            CoreError::WrongPin => "wrong_pin",
            CoreError::PinLocked(_) => "pin_locked",
            CoreError::PinNotSet => "pin_not_set",
            CoreError::Other(_) => "other",
        };
        WireError {
            code,
            message: e.to_string(),
        }
    }
}
