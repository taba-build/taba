//! What a client writes, and every reason taba won't write it.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use taba::__private::procedure::Declaration;

use super::{
    super::ts::{Ident, Ts},
    Dir, TypeScript, WriteError,
    file::{Files, Module, root_files, test_files},
};

impl TypeScript {
    /// The client's files, by directory.
    ///
    /// Every type goes in the client's `index.d.ts`, and each module with procedures gets an
    /// `index.js` and `index.d.ts` of its own.
    pub(super) fn files<'a>(&self, ts: Ts<'a>) -> Result<BTreeMap<Dir, Files<'a>>, WriteError> {
        let mut refusals = BTreeSet::new();
        for name in self.types.crates() {
            if Ident::new(name).is_none() {
                refusals.insert(Refusal::Crate(name));
            }
        }

        let modules = self.modules(&mut refusals);
        let root = root_files(ts, &self.types, !modules.is_empty());
        let mut files = BTreeMap::from([(Dir::default(), root)]);
        for module in &modules {
            files.insert(module.dir.clone(), module.files(ts));
        }

        if !self.test_runners.is_empty() {
            files.insert(Dir(vec!["test"]), test_files(ts, &modules));
            for runner in &self.test_runners {
                files.insert(Dir(vec!["test", runner.slug()]), runner.files(ts));
            }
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
            let dir = Dir(named.module());
            let module = modules.entry(dir.clone()).or_insert_with(|| Module::new(dir.clone()));
            if let Some(other) = module.procedures.insert(function, declaration) {
                let other = (other.named)().path();
                let clash = clashes.entry((dir, function));
                clash.or_insert_with(|| BTreeSet::from([other])).insert(named.path());
            }
        }

        for ((_, function), procedures) in clashes {
            refusals.insert(Refusal::Duplicate { procedures, function: function.0 });
        }

        modules.into_values().collect()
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

/// Refuses directories that differ only in casing, so every platform behaves the same.
fn refuse_folded<'a>(dirs: impl Iterator<Item = &'a Dir>, refusals: &mut BTreeSet<Refusal>) {
    let mut names = BTreeMap::new();
    for Dir(path) in dirs {
        for end in 1..=path.len() {
            let dir = Dir(path[..end].to_vec());
            let first = names.entry(dir.to_string().to_lowercase()).or_insert_with(|| dir.clone());
            if first.0.last() != dir.0.last() {
                refusals.insert(Refusal::Folded([first.clone(), dir]));
            }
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
    Folded([Dir; 2]),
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
                write!(f, "{first}, {second}: taba would write both, which differ only in casing")
            }
        }
    }
}
