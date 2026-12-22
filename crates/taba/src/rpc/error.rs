use core::fmt;

/// Failed to read a send.
#[derive(Debug)]
pub struct Error(Problem);

#[derive(Debug)]
enum Problem {
    Malformed(serde_json::Error),
}

impl Error {
    /// A body that isn't taba's.
    pub(crate) fn malformed(error: serde_json::Error) -> Self {
        Self(Problem::Malformed(error))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Problem::Malformed(error) => write!(f, "can't read what was sent: {error}"),
        }
    }
}

impl core::error::Error for Error {}
