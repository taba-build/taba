//! What a client writes, and every reason taba won't write it.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Path, PathBuf},
};

use taba::__private::procedure::Declaration;

use super::{
    super::ts::{Ident, Ts},
    ClientPath, FILE_DECLARATIONS, FILE_SCRIPT, TypeScript, WriteError,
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
    ) -> Result<BTreeMap<ClientPath, File<'a>>, WriteError> {
        let mut refusals = BTreeSet::new();
        for name in self.types.crates() {
            if Ident::new(name).is_none() {
                refusals.insert(Refusal::Crate(name));
            }
        }

        let modules = self.modules(&mut refusals);
        let connects = !modules.is_empty();
        let types = types_file(ts, &self.types, connects);
        let mut files = BTreeMap::from([(FILE_DECLARATIONS.to_owned(), types)]);
        if connects {
            files.insert(FILE_SCRIPT.to_owned(), root_script(ts));
        }

        for module in &modules {
            let dir = module.dir();
            files.insert(format!("{dir}/{FILE_SCRIPT}"), module.script(ts));
            files.insert(format!("{dir}/{FILE_DECLARATIONS}"), module.declarations(ts));
        }

        if !self.test_runners.is_empty() {
            files.extend(self.test_files(ts, &modules));
        }

        refuse_folded(files.keys(), &mut refusals);
        if !refusals.is_empty() {
            return Err(WriteError::refused(refusals));
        }

        Ok(files)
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
    fn test_files<'a>(&self, ts: Ts<'a>, modules: &[Module]) -> Vec<(ClientPath, File<'a>)> {
        let mut files = vec![
            (format!("test/{FILE_SCRIPT}"), procedures_script(ts, modules)),
            (format!("test/{FILE_DECLARATIONS}"), procedures_file(ts, modules)),
        ];
        for runner in &self.test_runners {
            let dir = format!("test/{}", runner.slug());
            files.push((format!("{dir}/{FILE_SCRIPT}"), runner.mock_script(ts)));
            files.push((format!("{dir}/{FILE_DECLARATIONS}"), runner.mock_declarations(ts)));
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

/// Refuses paths that differ only in casing, so every platform behaves the same.
fn refuse_folded<'a>(
    files: impl Iterator<Item = &'a ClientPath>,
    refusals: &mut BTreeSet<Refusal>,
) {
    let mut names = BTreeMap::new();
    for path in files.flat_map(|file| Path::new(file).ancestors()) {
        let first = *names.entry(path.to_string_lossy().to_lowercase()).or_insert(path);
        if first.file_name() != path.file_name() {
            refusals.insert(Refusal::Folded([first, path].map(Path::to_path_buf)));
        }
    }
}

/// A reason [`TypeScript::write`] failed.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Refusal {
    Name { procedure: String, function: &'static str },
    Dollar { procedure: String, function: &'static str },
    Duplicate { procedures: BTreeSet<String>, function: &'static str },
    Crate(&'static str),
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
            Self::Folded([first, second]) => {
                let (first, second) = (first.display(), second.display());
                write!(f, "{first}, {second}: taba would write both, which differ only in casing")
            }
        }
    }
}
