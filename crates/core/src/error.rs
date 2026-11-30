//! The error type of the core and the helpers that check input.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// A file could not be read.
    Io(std::io::Error),
    /// A file, a setting or a zone chart that the model cannot work with.
    /// The message names what is wrong and, where it helps, the value.
    InvalidInput(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "cannot read: {e}"),
            Error::InvalidInput(m) => write!(f, "invalid input: {m}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

pub(crate) fn invalid<T>(msg: impl Into<String>) -> Result<T, Error> {
    Err(Error::InvalidInput(msg.into()))
}

/// `value` must be a finite number in `[min, max]`.
pub(crate) fn in_range(name: &str, value: f64, min: f64, max: f64) -> Result<(), Error> {
    if value.is_finite() && value >= min && value <= max {
        Ok(())
    } else {
        invalid(format!(
            "{name} must be between {min} and {max}, got {value}"
        ))
    }
}

/// `value` must be a finite number above zero.
pub(crate) fn positive(name: &str, value: f64) -> Result<(), Error> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        invalid(format!("{name} must be greater than 0, got {value}"))
    }
}
