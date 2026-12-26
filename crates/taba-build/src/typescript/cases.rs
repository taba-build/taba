//! What [`serde_json`] writes and reads, using TypeScript's tsc to check declarations.

use std::fmt::{self, Debug};

use serde_core::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use taba::{
    __private::typescript::{Direction, Named, Shape},
    Input, Output,
};
use taba_rolldown::oxc::{
    allocator::Allocator,
    codegen::{Codegen, Context, Gen},
};

use super::{Declaring, Printer, ts::Ts};

/// JSON that tsc checks against declarations, like taba crate's rustc ui tests.
///
/// Expected failures have `@ts-expect-error` to ensure that specific error happens.
#[derive(Debug)]
pub struct Cases {
    specifier: &'static str,
    groups: Vec<Group>,
    round_trips: Vec<RoundTrip>,
}

/// A value that starts in Rust, goes through TypeScript, and back.
#[derive(Debug)]
pub struct RoundTrip {
    /// Without generic arguments.
    pub name: &'static str,

    /// As `Debug` prints it.
    pub value: String,

    /// What serde_json writes for it.
    pub json: String,

    /// What serde reads from TypeScript's JSON, as `Debug` prints it.
    pub read: fn(&str) -> String,
}

/// JSON tsc checks against one declaration, as one array.
#[derive(Debug)]
struct Group {
    shape: &'static Shape,
    cases: Vec<Case>,
}

#[derive(Debug)]
struct Case {
    json: Value,
    error: Option<serde_json::Error>,
}

impl Cases {
    /// Cases with no JSON to check, against the declarations at `specifier`.
    pub fn new(specifier: &'static str) -> Self {
        Self { specifier, groups: Vec::new(), round_trips: Vec::new() }
    }

    /// The JSON [`serde_json`] writes for each of `values`, which `T`'s declaration must accept.
    pub fn output<T: Output + Serialize>(&mut self, values: &[T]) {
        let cases = values.iter().map(|value| {
            let json = serde_json::to_value(value).expect("the case serializes");
            Case { json, error: None }
        });
        self.groups.push(Group { shape: const { &T::__SHAPE }, cases: cases.collect() });
    }

    /// `json`, each of which `T`'s declaration must accept exactly when [`serde_json`] reads it.
    pub fn input<T: Input + DeserializeOwned>(&mut self, json: &[&str]) {
        let cases = json.iter().map(|&text| {
            let error = serde_json::from_str::<T>(text).err();
            let json = serde_json::from_str(text).expect("the case is JSON");
            Case { json, error }
        });
        self.groups.push(Group { shape: const { &T::__SHAPE }, cases: cases.collect() });
    }

    /// [`Cases::output`] for `values`, plus a [`RoundTrip`] for each.
    pub fn both<T: Output + Serialize + DeserializeOwned + Debug>(&mut self, values: &[T]) {
        self.output(values);
        let name = named(const { &T::__SHAPE }).name;
        self.round_trips.extend(values.iter().map(|value| RoundTrip {
            name,
            value: format!("{value:?}"),
            json: serde_json::to_string(value).expect("the case serializes"),
            read: |json| format!("{:?}", serde_json::from_str::<T>(json)),
        }));
    }

    /// Each value [`Cases::both`] took.
    pub fn round_trips(&self) -> &[RoundTrip] {
        &self.round_trips
    }
}

impl fmt::Display for Cases {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let allocator = Allocator::default();
        let printer = Printer::new(Ts::new(&allocator));
        let import = printer.import_types(self.specifier);
        f.write_str(&Codegen::new().build(&printer.finish([import], Vec::new()).program).code)?;

        for group in &self.groups {
            write!(f, "\n{group}")?;
        }

        Ok(())
    }
}

/// Written as text, since oxc's codegen won't print a comment before an array element.
impl fmt::Display for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Named { name, direction, .. } = named(self.shape);
        match direction {
            Direction::Output => writeln!(f, "// `{name}` as JSON.parse reads it from serde_json")?,
            Direction::Input => writeln!(f, "// `{name}` as serde_json reads it")?,
        }
        f.write_str("void ([\n")?;
        for Case { json, error } in &self.cases {
            if let Some(error) = error {
                writeln!(f, "// @ts-expect-error serde_json: {error}")?;
            }
            writeln!(f, "{json},")?;
        }
        writeln!(f, "] satisfies {}[]);", declared(self.shape))
    }
}

/// The derived type `shape` refers to.
fn named(shape: &Shape) -> &'static Named {
    let Shape::Reference(named, _) = shape else { panic!("only a derived type has cases") };
    named()
}

/// `$.app.foo.Bar`, the declaration `shape` refers to.
fn declared(shape: &Shape) -> String {
    let allocator = Allocator::default();
    let mut printer = Printer::new(Ts::new(&allocator));
    let mut codegen = Codegen::new();
    Declaring::new(&mut printer, named(shape)).ty(shape).print(&mut codegen, Context::default());
    codegen.into_source_text()
}
