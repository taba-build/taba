//! Turning a client's files into text.

use std::{
    collections::BTreeMap,
    env, io,
    path::{self, Path, PathBuf},
    process::Command,
};

use sugar_path::SugarPath;

use super::{DECLARATIONS_FILE, MAP_FILE, MARKER, TypeScript, WriteError, file::File, map};

impl TypeScript {
    /// The client's [files](Self::files) through `transform`, each `index.d.ts` with its map.
    pub(super) fn finished(
        &mut self,
        files: Vec<(PathBuf, File)>,
        root: &Path,
    ) -> Result<BTreeMap<PathBuf, String>, WriteError> {
        let mut finished = BTreeMap::new();
        for (path, mut file) in files {
            let (File::Script(text) | File::Declarations { text, .. }) = &mut file;
            *text = format!("{MARKER}\n{text}");
            if let Some(transform) = &mut self.transform {
                *text =
                    transform(&path, text).map_err(|error| WriteError::transform(&path, error))?;
            }
            let text = match file {
                File::Script(text) => text,
                File::Declarations { text, origins } => {
                    let mut dir = path::absolute(&path).map_err(WriteError::pathed(&path))?;
                    dir.pop();
                    let map = map::map(DECLARATIONS_FILE, &text, &origins, |file| {
                        source(root, &dir, file)
                    });
                    finished.insert(path.with_file_name(MAP_FILE), map);
                    text
                }
            };
            finished.insert(path, text);
        }
        Ok(finished)
    }
}

/// The root of the workspace the app builds in, where a relative [`Location::file`] starts.
///
/// `cargo run` and `cargo test` set `CARGO` and `CARGO_MANIFEST_DIR` for the process they start.
///
/// [`Location::file`]: std::panic::Location::file
pub(super) fn workspace() -> Result<PathBuf, WriteError> {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.args(["locate-project", "--workspace", "--message-format", "plain"]);
    if let Some(dir) = env::var_os("CARGO_MANIFEST_DIR") {
        cargo.arg("--manifest-path").arg(Path::new(&dir).join("Cargo.toml"));
    }
    let output = cargo.output().map_err(WriteError::workspace)?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(WriteError::workspace(io::Error::other(error.trim())));
    }
    // cargo refuses a path it can't print as Unicode
    let mut root = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim_end());
    root.pop();
    Ok(root)
}

/// `file`, as a declaration map in the absolute `dir` names it.
fn source(root: &Path, dir: &Path, file: &str) -> String {
    // `join` keeps a file that's already absolute, like one outside the workspace
    root.join(file).relative(dir).to_slash_lossy().into_owned()
}
