use alloc::string::String;
use core::{fmt, str::Utf8Error};

use super::wire::SafeInteger;

/// A session ended, or failed to read a send.
#[derive(Debug)]
pub struct Error(Problem);

#[derive(Debug)]
enum Problem {
    Utf8(Utf8Error),
    Malformed(serde_json::Error),
    NoRequest(String),
    SecondNext(SafeInteger),
    Ended,
}

impl Error {
    pub(crate) fn utf8(error: Utf8Error) -> Self {
        Self(Problem::Utf8(error))
    }

    /// A body that isn't taba's.
    pub(crate) fn malformed(error: serde_json::Error) -> Self {
        Self(Problem::Malformed(error))
    }

    pub(crate) fn no_request(procedure: String) -> Self {
        Self(Problem::NoRequest(procedure))
    }

    /// A second `Next` before the first was answered.
    pub(crate) fn second_next(id: SafeInteger) -> Self {
        Self(Problem::SecondNext(id))
    }

    pub(crate) fn ended() -> Self {
        Self(Problem::Ended)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Problem::Utf8(error) => write!(f, "messages aren't utf8: {error}"),
            Problem::Malformed(error) => write!(f, "can't parse a message: {error}"),
            Problem::NoRequest(procedure) => write!(f, "`{procedure}` was sent without a request"),
            Problem::SecondNext(id) => {
                write!(f, "async iterator {id} got another `Next` before answering the last one")
            }
            Problem::Ended => write!(f, "this session has ended"),
        }
    }
}

impl core::error::Error for Error {}
