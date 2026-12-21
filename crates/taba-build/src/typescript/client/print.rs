//! Turning a client's files into text.

use std::{
    collections::BTreeMap,
    env, io,
    path::{self, Path, PathBuf},
    process::Command,
};

use sugar_path::SugarPath;
use taba_rolldown::oxc::{
    allocator::Allocator, codegen::Codegen, parser::Parser, span::SourceType,
};

use super::{
    FILE_DECLARATIONS, FILE_MAP, MARKER, TypeScript, WriteError, disk::Found, file::File, map,
};

impl TypeScript {
    /// The client's [files](Self::files) through `transform`, each `index.d.ts` with its map.
    pub(super) fn finished(
        &mut self,
        files: Vec<(PathBuf, File)>,
        found: &BTreeMap<PathBuf, Found>,
        root: &Path,
    ) -> Result<BTreeMap<PathBuf, String>, WriteError> {
        let mut finished = BTreeMap::new();
        for (path, file) in files {
            let text = format!("{MARKER}\n{file}");
            let text = match (found.get(&path), &mut self.transform) {
                (Some(Found::Taba(disk)), _) if only_formatted(disk, &text, file.source_type()) => {
                    disk.clone()
                }
                (_, Some(transform)) => {
                    transform(&path, &text).map_err(|error| WriteError::transform(&path, error))?
                }
                (_, None) => text,
            };

            if let File::Declarations { origins, .. } = file {
                let mut dir = path::absolute(&path).map_err(WriteError::pathed(&path))?;
                dir.pop();
                let source = |file: &str| source(root, &dir, file);
                let map = map::map(FILE_DECLARATIONS, &text, &origins, source);
                finished.insert(path.with_file_name(FILE_MAP), map);
            }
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

/// Whether `disk` is `text` reformatted, since codegen prints both the same.
fn only_formatted(disk: &str, text: &str, source_type: SourceType) -> bool {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, disk, source_type).parse();

    parsed.diagnostics.is_empty() && Codegen::new().build(&parsed.program).code == text
}
