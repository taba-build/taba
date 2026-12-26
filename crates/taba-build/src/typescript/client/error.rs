use std::{collections::BTreeSet, fmt, io, path::PathBuf};

use super::resolve::Refusal;

/// Failed to write a client.
#[derive(Debug)]
pub struct WriteError(Kind);

#[derive(Debug)]
enum Kind {
    Refused(BTreeSet<Refusal>),
    Io { path: PathBuf, error: io::Error },
    OutDir,
}

impl WriteError {
    pub(super) fn pathed(path: impl Into<PathBuf>) -> impl FnOnce(io::Error) -> Self {
        |error| Self(Kind::Io { path: path.into(), error })
    }

    pub(super) fn refused(refusals: BTreeSet<Refusal>) -> Self {
        Self(Kind::Refused(refusals))
    }

    pub(super) fn out_dir() -> Self {
        Self(Kind::OutDir)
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
            Kind::OutDir => f.write_str("failed client write: not in a build script (no $OUT_DIR)"),
        }
    }
}

impl std::error::Error for WriteError {}
