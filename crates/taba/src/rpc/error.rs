use alloc::string::String;
use core::{fmt, str::Utf8Error};

use super::wire::Header;

/// Failed to read a send.
#[derive(Debug)]
pub struct Error(Problem);

#[derive(Debug)]
enum Problem {
    Utf8(Utf8Error),
    Malformed(serde_json::Error),
    NoRequest(String),
}

impl Error {
    pub(crate) fn utf8(error: Utf8Error) -> Self {
        Self(Problem::Utf8(error))
    }

    /// A body that isn't taba's.
    pub(crate) fn malformed(error: serde_json::Error) -> Self {
        Self(Problem::Malformed(error))
    }

    pub(crate) fn no_request(header: &Header) -> Self {
        Self(Problem::NoRequest(header.procedure.clone()))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("can't read what was sent: ")?;
        match &self.0 {
            Problem::Utf8(error) => write!(f, "{error}"),
            Problem::Malformed(error) => write!(f, "{error}"),
            Problem::NoRequest(procedure) => write!(f, "no request for `{procedure}`"),
        }
    }
}

impl core::error::Error for Error {}
