//! Replacing the files taba wrote in a client's directory.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use super::{FILE_DECLARATIONS, FILE_MAP, FILE_SCRIPT, MARKER, WriteError};

pub(super) enum Found {
    Dir,
    Other,

    /// A file Taba wrote.
    Taba(String),
}

pub(super) enum Change {
    RemoveFile(PathBuf),
    RemoveDir(PathBuf),
    Write(PathBuf, String),
}

pub(super) fn apply(changes: Vec<Change>) -> Result<(), WriteError> {
    for change in changes {
        match change {
            Change::RemoveFile(path) => {
                fs::remove_file(&path).map_err(WriteError::pathed(path))?;
            }
            Change::RemoveDir(path) => {
                fs::remove_dir(&path).map_err(WriteError::pathed(path))?;
            }
            Change::Write(path, contents) => {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(WriteError::pathed(parent))?;
                }
                fs::write(&path, contents).map_err(WriteError::pathed(path))?;
            }
        }
    }

    Ok(())
}

/// Doesn't follow symlinks, so nothing it finds is outside `dir`.
pub(super) fn walk(dir: &Path) -> Result<BTreeMap<PathBuf, Found>, WriteError> {
    let mut found = BTreeMap::new();
    let mut maps = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(WriteError::io(&dir, error)),
        };

        for entry in entries {
            let entry = entry.map_err(WriteError::pathed(&dir))?;
            let name = entry.file_name();
            let path = entry.path();
            let kind = entry.file_type().map_err(WriteError::pathed(&path))?;
            let read = || fs::read(&path).map_err(WriteError::pathed(&path));
            if kind.is_dir() {
                dirs.push(path.clone());
                found.insert(path, Found::Dir);
            } else if kind.is_file() && name == FILE_MAP {
                let contents = read()?;
                maps.push((path, contents));
            } else if kind.is_file() && (name == FILE_SCRIPT || name == FILE_DECLARATIONS) {
                let text = String::from_utf8(read()?).ok().filter(|text| text.starts_with(MARKER));
                found.insert(path, text.map_or(Found::Other, Found::Taba));
            } else {
                found.insert(path, Found::Other);
            }
        }
    }

    // a declaration map can't (currently) hold `MARKER`, so simply check its declarations file
    for (path, contents) in maps {
        let declarations = path.with_file_name(FILE_DECLARATIONS);
        let taba = matches!(found.get(&declarations), Some(Found::Taba(_)));
        let text = String::from_utf8(contents).ok().filter(|_| taba);
        found.insert(path, text.map_or(Found::Other, Found::Taba));
    }

    Ok(found)
}
