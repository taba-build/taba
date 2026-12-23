//! Turning a client's files into text.

use std::{
    collections::BTreeMap,
    env, io,
    path::{self, Path, PathBuf},
    process::Command,
};

use serde::Deserialize;
use sugar_path::SugarPath;
use taba::__private::typescript::Location;

use super::{
    ClientPath, FILE_DECLARATIONS, FILE_MAP, HEADER, TypeScript, WriteError, file::File, map,
};

impl TypeScript {
    /// The client's [files](Self::files) through `transform`, each `index.d.ts` with its map.
    pub(super) fn finished(
        &mut self,
        files: BTreeMap<ClientPath, File>,
        packages: &[Package],
    ) -> Result<Vec<(PathBuf, String)>, WriteError> {
        let mut finished = Vec::new();
        for (path, file) in files {
            let path = self.dir.join(path);
            let mut text = format!("{HEADER}\n{file}");
            if let Some(transform) = &mut self.transform {
                text =
                    transform(&path, &text).map_err(|error| WriteError::transform(&path, error))?;
            }

            if let File::Declarations { origins, .. } = file {
                let mut dir = path::absolute(&path).map_err(WriteError::pathed(&path))?;
                dir.pop();
                let source = |at| source(packages, &dir, at);
                let map = map::map(FILE_DECLARATIONS, &text, &origins, source);
                finished.push((path.with_file_name(FILE_MAP), map));
            }
            finished.push((path, text));
        }

        Ok(finished)
    }
}

/// A crate in `cargo metadata`.
#[derive(Deserialize)]
pub(super) struct Package {
    name: String,
    version: String,
    manifest_path: PathBuf,
}

/// Where each crate's source is, which a [`Location`] leaves out.
pub(super) fn packages() -> io::Result<Vec<Package>> {
    #[derive(Deserialize)]
    struct Metadata {
        packages: Vec<Package>,
    }

    // without the filter, cargo downloads other platforms' crates too
    let metadata = cargo(&["metadata", "--format-version=1", "--filter-platform=host-tuple"])?;
    let metadata: Metadata = serde_json::from_slice(&metadata)?;
    Ok(metadata.packages)
}

/// What `cargo` prints for `args`, run on the app's own manifest.
fn cargo(args: &[&str]) -> io::Result<Vec<u8>> {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.args(args);
    if let Some(dir) = env::var_os("CARGO_MANIFEST_DIR") {
        cargo.arg("--manifest-path").arg(Path::new(&dir).join("Cargo.toml"));
    }

    let output = cargo.output()?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(error.trim()));
    }

    Ok(output.stdout)
}

/// `at`'s file, as a declaration map in the absolute `dir` names it.
fn source(packages: &[Package], dir: &Path, at: Location) -> Option<String> {
    let package = packages.iter().find(|it| it.name == at.package && it.version == at.version)?;
    let file = package.manifest_path.parent()?.join(at.file);
    Some(file.relative(dir).to_slash_lossy().into_owned())
}
