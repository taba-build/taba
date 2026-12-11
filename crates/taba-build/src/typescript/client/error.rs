use std::{collections::BTreeSet, fmt, io, path::PathBuf};

/// Failed to write a client.
#[derive(Debug)]
pub struct WriteError(Kind);

#[derive(Debug)]
enum Kind {
    Refused(BTreeSet<Refusal>),
    Io { path: PathBuf, error: io::Error },
    Transform { path: PathBuf, error: io::Error },
    Workspace(io::Error),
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

    pub(super) fn workspace(error: io::Error) -> Self {
        Self(Kind::Workspace(error))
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
            Kind::Workspace(error) => write!(f, "failed workspace lookup for the client: {error}"),
        }
    }
}

impl std::error::Error for WriteError {}

/// A reason [`TypeScript::write`](super::TypeScript::write) failed.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Refusal {
    Name { procedure: String, function: &'static str },
    Dollar { procedure: String, function: &'static str },
    Duplicate { procedures: BTreeSet<String>, function: &'static str },
    Crate(&'static str),
    Unmarked(PathBuf),
    Casing { found: PathBuf, wanted: PathBuf },
    Folded([PathBuf; 2]),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name { procedure, function } => write!(
                f,
                "`{procedure}`: can't export as `{function}`, so set its `Procedure::NAME`"
            ),
            Self::Dollar { procedure, function } => write!(
                f,
                "`{procedure}`: `{function}` starts with `$`, which taba currently reserves"
            ),
            Self::Duplicate { procedures, function } => {
                let procedures: Vec<_> =
                    procedures.iter().map(|path| format!("`{path}`")).collect();
                let procedures = procedures.join(", ");
                write!(
                    f,
                    "{procedures}: each would export as `{function}`, so set \
                     `Procedure::NAME` on all but one"
                )
            }
            Self::Crate(name) => write!(f, "crate `{name}`: can't name a namespace in the client"),
            Self::Unmarked(path) => write!(f, "{}: taba didn't write it", path.display()),
            Self::Casing { found, wanted } => {
                let (found, wanted) = (found.display(), wanted.display());
                write!(f, "{found}: differs from taba's {wanted} only in casing")
            }
            Self::Folded([first, second]) => {
                let (first, second) = (first.display(), second.display());
                write!(f, "{first}, {second}: taba would write both, which differ only in casing")
            }
        }
    }
}
