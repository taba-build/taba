//! What a client writes, and every reason taba won't write it.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Path, PathBuf},
};

use taba::__private::procedure::Declaration;

use super::{
    super::ts::{Ident, Ts},
    FILE_DECLARATIONS, FILE_SCRIPT, TypeScript,
    disk::{Change, Found},
    file::{File, Module, procedures_file, procedures_script, root_script, types_file},
};

impl TypeScript {
    /// The client's files.
    ///
    /// Every type goes in the client's `index.d.ts`, and each module with procedures gets an
    /// `index.js` and `index.d.ts` of its own.
    pub(super) fn files<'a>(
        &self,
        ts: Ts<'a>,
        refusals: &mut BTreeSet<Refusal>,
    ) -> Vec<(PathBuf, File<'a>)> {
        for name in self.types.crates() {
            if Ident::new(name).is_none() {
                refusals.insert(Refusal::Crate(name));
            }
        }

        let modules = self.modules(refusals);
        let connects = !modules.is_empty();
        let types = types_file(ts, &self.types, connects);
        let mut files = vec![(self.dir.join(FILE_DECLARATIONS), types)];
        if connects {
            files.push((self.dir.join(FILE_SCRIPT), root_script(ts)));
        }

        for module in &modules {
            let dir = self.dir.join(module.dir());
            files.push((dir.join(FILE_SCRIPT), module.script(ts)));
            files.push((dir.join(FILE_DECLARATIONS), module.declarations(ts)));
        }

        if !self.test_runners.is_empty() {
            files.extend(self.test_files(ts, &modules));
        }

        files
    }

    /// The modules with procedures, refusing each name a module can't export.
    fn modules(&self, refusals: &mut BTreeSet<Refusal>) -> Vec<Module<'_>> {
        let mut modules = BTreeMap::new();
        let mut clashes = BTreeMap::new();
        for declaration in self.procedures.values() {
            let function = match function_name(declaration) {
                Ok(function) => function,
                Err(refusal) => {
                    refusals.insert(refusal);
                    continue;
                }
            };

            let named = (declaration.named)();
            let module =
                modules.entry(named.module()).or_insert_with(|| Module::new(named.module()));
            if let Some(other) = module.procedures.insert(function, declaration) {
                let other = (other.named)().path();
                let clash = clashes.entry((named.module(), function));
                clash.or_insert_with(|| BTreeSet::from([other])).insert(named.path());
            }
        }

        for ((_, function), procedures) in clashes {
            refusals.insert(Refusal::Duplicate { procedures, function: function.0 });
        }

        modules.into_values().collect()
    }

    /// The `test` directory, which exports every procedure and a mock for each test runner.
    fn test_files<'a>(&self, ts: Ts<'a>, modules: &[Module]) -> Vec<(PathBuf, File<'a>)> {
        let dir = self.dir.join("test");
        let mut files = vec![
            (dir.join(FILE_SCRIPT), procedures_script(ts, modules)),
            (dir.join(FILE_DECLARATIONS), procedures_file(ts, modules)),
        ];
        for runner in &self.test_runners {
            let dir = dir.join(runner.slug());
            files.push((dir.join(FILE_SCRIPT), runner.mock_script(ts)));
            files.push((dir.join(FILE_DECLARATIONS), runner.mock_declarations(ts)));
        }

        files
    }
}

/// The name a procedure's function exports as.
fn function_name(declaration: &Declaration) -> Result<Ident<'static>, Refusal> {
    let procedure = (declaration.named)().path();
    let function = declaration.function;
    if function.starts_with('$') {
        return Err(Refusal::Dollar { procedure, function });
    }

    Ident::new(function).ok_or(Refusal::Name { procedure, function })
}

/// The changes that replace the files taba wrote with `files`.
///
/// Refuses anything else in the way. Case doesn't matter, so every platform behaves the same.
pub(super) fn plan(
    found: &BTreeMap<PathBuf, Found>,
    files: BTreeMap<PathBuf, String>,
    refusals: &mut BTreeSet<Refusal>,
) -> Vec<Change> {
    let dirs: BTreeSet<&Path> = files.keys().flat_map(|path| path.ancestors().skip(1)).collect();
    let mut names = BTreeMap::new();
    for path in files.keys().flat_map(|path| path.ancestors()) {
        let first = *names.entry(lowercase(path)).or_insert(path);
        if first.file_name() != path.file_name() {
            refusals.insert(Refusal::Folded([first, path].map(Path::to_path_buf)));
        }
    }
    let held: BTreeSet<&Path> = found.keys().filter_map(|path| path.parent()).collect();

    let mut left = BTreeSet::new();
    let mut changes = Vec::new();

    // `rev` reaches a directory's contents before the directory
    for (path, found) in found.iter().rev() {
        let path = path.as_path();
        let stays = match found {
            Found::Taba(_) if files.contains_key(path) => true,
            Found::Taba(_) => {
                changes.push(Change::RemoveFile(path.to_path_buf()));
                false
            }

            Found::Dir if dirs.contains(path) => true,
            Found::Dir if held.contains(path) && !left.contains(path) => {
                changes.push(Change::RemoveDir(path.to_path_buf()));
                false
            }

            _ => {
                match (found, names.get(&lowercase(path))) {
                    (_, Some(&wanted)) if wanted.file_name() != path.file_name() => {
                        let wanted = wanted.to_path_buf();
                        refusals.insert(Refusal::Casing { found: path.to_path_buf(), wanted });
                    }
                    (Found::Dir, Some(&wanted)) if dirs.contains(wanted) => {}
                    (_, Some(_)) => {
                        refusals.insert(Refusal::Unmarked(path.to_path_buf()));
                    }
                    (_, None) => {}
                }
                true
            }
        };

        if stays && let Some(parent) = path.parent() {
            left.insert(parent);
        }
    }

    // last, or removing a stale `Foo` takes the new `foo` with it on a case-insensitive disk
    for (path, contents) in files {
        match found.get(&path) {
            Some(Found::Taba(disk)) if disk == contents.as_bytes() => {}
            _ => changes.push(Change::Write(path, contents)),
        }
    }

    changes
}

fn lowercase(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// A reason [`TypeScript::write`] failed.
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
