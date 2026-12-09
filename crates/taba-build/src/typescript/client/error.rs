use std::{fmt, io, path::PathBuf};

/// Failed to write a client.
#[derive(Debug)]
pub struct WriteError(Kind);

#[derive(Debug)]
enum Kind {
    Reserved { procedure: String, function: &'static str },
    Duplicate { procedures: [String; 2], function: &'static str },
    Unmarked(PathBuf),
    Io { path: PathBuf, error: io::Error },
    Transform { path: PathBuf, error: io::Error },
    Workspace(io::Error),
}

impl WriteError {
    pub(super) fn pathed(path: impl Into<PathBuf>) -> impl FnOnce(io::Error) -> Self {
        |error| Self::io(path, error)
    }

    pub(super) fn reserved(procedure: String, function: &'static str) -> Self {
        Self(Kind::Reserved { procedure, function })
    }

    pub(super) fn duplicate(procedures: [String; 2], function: &'static str) -> Self {
        Self(Kind::Duplicate { procedures, function })
    }

    pub(super) fn unmarked(path: impl Into<PathBuf>) -> Self {
        Self(Kind::Unmarked(path.into()))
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
            Kind::Reserved { procedure, function } => {
                write!(
                    f,
                    "failed client for `{procedure}`: `{function}` can't name a JavaScript \
                     function, so set its `Procedure::NAME`"
                )
            }
            Kind::Duplicate { procedures: [first, second], function } => {
                write!(
                    f,
                    "failed client for `{first}` and `{second}`: both would export as \
                     `{function}`, so set `Procedure::NAME` on one"
                )
            }
            Kind::Unmarked(path) => {
                write!(f, "failed client write of {}: taba didn't write it", path.display())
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
