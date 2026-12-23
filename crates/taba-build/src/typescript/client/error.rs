use std::{collections::BTreeSet, fmt, io, path::PathBuf};

use super::resolve::Refusal;

/// Failed to write a client.
#[derive(Debug)]
pub struct WriteError(Kind);

#[derive(Debug)]
enum Kind {
    Refused(BTreeSet<Refusal>),
    Io { path: PathBuf, error: io::Error },
    Transform { path: PathBuf, error: io::Error },
    Metadata(io::Error),
}

impl WriteError {
    pub(super) fn pathed(path: impl Into<PathBuf>) -> impl FnOnce(io::Error) -> Self {
        |error| Self::io(path, error)
    }

    pub(super) fn refused(refusals: BTreeSet<Refusal>) -> Self {
        Self(Kind::Refused(refusals))
    }

    pub(super) fn io(path: impl Into<PathBuf>, error: io::Error) -> Self {
        Self(Kind::Io { path: path.into(), error })
    }

    pub(super) fn transform(path: impl Into<PathBuf>, error: io::Error) -> Self {
        Self(Kind::Transform { path: path.into(), error })
    }

    pub(super) fn metadata(error: io::Error) -> Self {
        Self(Kind::Metadata(error))
    }
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Kind::Refused(refusals) => {
                f.write_str("failed client write:")?;
                refusals.iter().try_for_each(|refusal| write!(f, "\n\t{refusal}"))
            }
            Kind::Io { path, error } => {
                write!(f, "failed client write of {}: {error}", path.display())
            }
            Kind::Transform { path, error } => {
                write!(f, "failed client transform of {}: {error}", path.display())
            }
            Kind::Metadata(error) => write!(f, "failed cargo metadata for the client: {error}"),
        }
    }
}

impl std::error::Error for WriteError {}
