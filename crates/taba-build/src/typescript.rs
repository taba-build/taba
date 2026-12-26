//! TypeScript declarations for Rust types.
//!
//! Every helper and import taba adds starts with `$`, which no Rust name can hold.

use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    mem,
};

use taba::__private::typescript::{
    Direction, Location, Named, Object, Optionality, Property, Rest, Shape, Variant,
};
use taba_rolldown::oxc::{
    ast::ast::{Program, Statement, TSSignature, TSType},
    span::{SPAN, SourceType},
};

use self::ts::{Comments, Ident, Ts};

#[cfg(feature = "test")]
pub(crate) mod cases;
pub(crate) mod client;
mod ts;

/// Where each name in a file is in the Rust source.
///
/// A type's name is like `app.shop.Buy.Input`, and a key's is like `app.shop.Buy.Input:item:price`,
/// since no Rust name can hold a `:`.
///
/// Union members can share a key, so each name has one location per use, in print order.
type Origins = BTreeMap<String, Vec<Option<Location>>>;

/// The member of an input's namespace that declares it, like `Foo.Input`.
const INPUT: Ident = Ident("Input");

/// The name a file imports the declared types as, like `$.app.Foo`.
const TYPES: Ident = Ident("$");

/// The Rust types a client declares.
#[derive(Debug, Default)]
struct Declarations {
    types: BTreeSet<Declared>,
}

#[derive(Debug)]
struct Declared(&'static Named);

impl Ord for Declared {
    fn cmp(&self, other: &Self) -> Ordering {
        let module_path = self.0.module_path.cmp(other.0.module_path);
        let name = self.0.name.cmp(other.0.name);
        let direction = self.0.direction.cmp(&other.0.direction);
        module_path.then(name).then(direction)
    }
}

impl PartialEq for Declared {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Declared {}

impl PartialOrd for Declared {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Declarations {
    fn add(&mut self, shape: &Shape) {
        match shape {
            Shape::Reference(named, arguments) => {
                let named = named();

                // each type once, which also ends a recursive type's walk
                if self.types.insert(Declared(named)) {
                    self.add(&named.shape);
                }
                self.add_all(*arguments);
            }
            Shape::Marked(_, item) | Shape::Array(item) | Shape::Record(item) => self.add(item),
            Shape::Tuple(items) | Shape::Union(items) | Shape::Untagged(items) => {
                self.add_all(*items)
            }
            Shape::Object(object) => self.add_object(object),
            Shape::Tagged { variants, .. } => {
                for variant in *variants {
                    self.add_object(&variant.object);
                }
            }

            // purposefully exhaustive
            Shape::Boolean
            | Shape::Integer
            | Shape::BigInt
            | Shape::Float
            | Shape::Number
            | Shape::String
            | Shape::Null
            | Shape::Never
            | Shape::Literal(_)
            | Shape::Parameter(_) => {}
        }
    }

    fn add_object(&mut self, object: &Object) {
        self.add_all(object.properties.iter().map(|property| &property.shape));
        if let Rest::Flattened(shapes) = object.rest {
            self.add_all(shapes);
        }
    }

    fn add_all<'s>(&mut self, shapes: impl IntoIterator<Item = &'s Shape>) {
        for shape in shapes {
            self.add(shape);
        }
    }

    /// Each type's crate, which is also its top-level TypeScript namespace.
    fn crates(&self) -> BTreeSet<&'static str> {
        self.types.iter().map(|declared| declared.0.module()[0]).collect()
    }

    /// `declare namespace app.foo { ... }` for each module's types, in `printer`'s file.
    fn modules<'a>(&self, printer: &mut Printer<'a>) -> Vec<Statement<'a>> {
        let types: Vec<_> = self.types.iter().map(|declared| declared.0).collect();
        let modules = types.chunk_by(|first, second| first.module_path == second.module_path);
        modules.map(|types| printer.module(types)).collect()
    }
}

/// A declarations file, and where each of its declarations comes from.
struct DeclarationsFile<'a> {
    program: Program<'a>,
    origins: Origins,
}

/// Our TypeScript utility types, only included when used.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Utility {
    /// Merges `#[serde(flatten)]` fields into the surrounding object.
    Flatten,
}

impl Utility {
    /// The name a file imports it as, like `$flatten`.
    fn name(self) -> Ident<'static> {
        match self {
            Self::Flatten => Ident("$flatten"),
        }
    }

    fn source(self) -> &'static str {
        match self {
            Self::Flatten => include_str!("flatten.d.ts"),
        }
    }
}

/// A declarations file as it's built, and what every declaration in it shares.
struct Printer<'a> {
    ts: Ts<'a>,
    comments: Comments,
    origins: Origins,
    utilities: BTreeSet<Utility>,
}

impl<'a> Printer<'a> {
    fn new(ts: Ts<'a>) -> Self {
        Self {
            ts,
            comments: Comments::default(),
            origins: Origins::new(),
            utilities: BTreeSet::new(),
        }
    }

    fn finish(
        self,
        imports: impl IntoIterator<Item = Statement<'a>>,
        body: Vec<Statement<'a>>,
    ) -> DeclarationsFile<'a> {
        let statements = imports.into_iter().chain(body);
        let program = self.ts.program(SourceType::d_ts(), self.comments, statements);
        DeclarationsFile { program, origins: self.origins }
    }

    /// `import type * as $ from "{specifier}";`.
    fn import_types(&self, specifier: &str) -> Statement<'a> {
        let ts = self.ts;
        ts.import_type([ts.namespace_import(TYPES)], specifier)
    }

    /// `declare namespace app.foo { ... }`, with a single Rust module's types.
    fn module(&mut self, types: &[&Named]) -> Statement<'a> {
        let ts = self.ts;
        let path = types[0].module();
        let declarations = types.iter().map(|named| match named.direction {
            Direction::Output => self.alias(Ident(named.name), named),
            Direction::Input => self.input(&path, named),
        });
        ts.declare_namespace(Ident(path[0]), &path[1..], declarations).into()
    }

    /// `export namespace Foo { export type Input = ...; }`
    fn input(&mut self, path: &[&str], named: &Named) -> Statement<'a> {
        let ts = self.ts;
        let input = self.alias(INPUT, named);
        self.origin([path, &[named.name]].concat().join("."), named.location);
        ts.export(SPAN, ts.namespace(Ident(named.name), [input]))
    }

    /// `export type Foo<T> = ...;`, with `named`'s docs, parameters and shape.
    fn alias(&mut self, name: Ident<'a>, named: &Named) -> Statement<'a> {
        let ts = self.ts;
        let span = self.comments.jsdoc(named.docs);

        let mut declaring = Declaring::new(self, named);
        declaring.file.origin(declaring.name.clone(), named.location);
        let ty = declaring.ty(&named.shape);

        let parameters = named.parameters.iter().map(|&parameter| Ident(parameter));
        ts.export(span, ts.type_alias(name, parameters, ty))
    }

    /// Uses a type from `utility`, like `$flatten.Output<...>`, and imports it.
    fn utility(
        &mut self,
        utility: Utility,
        name: &str,
        arguments: impl IntoIterator<Item = TSType<'a>>,
    ) -> TSType<'a> {
        self.utilities.insert(utility);
        self.ts.qualified(utility.name(), [name], arguments)
    }

    fn origin(&mut self, name: String, at: Option<Location>) {
        self.origins.entry(name).or_default().push(at);
    }
}

/// One type's declaration, whose parameters and direction decide how its shapes print.
struct Declaring<'p, 'a> {
    file: &'p mut Printer<'a>,
    named: &'p Named,

    /// The name of what's printing, as in [`Origins`].
    name: String,
}

impl<'p, 'a> Declaring<'p, 'a> {
    fn new(file: &'p mut Printer<'a>, named: &'p Named) -> Self {
        Self { file, named, name: path(named).join(".") }
    }

    fn ty(&mut self, shape: &Shape) -> TSType<'a> {
        let ts = self.file.ts;
        match shape {
            Shape::Boolean => ts.boolean(),
            Shape::Integer | Shape::BigInt | Shape::Float | Shape::Number => ts.number(),
            Shape::Marked(_, shape) => self.ty(shape),
            Shape::String => ts.string(),
            Shape::Null => ts.null(),
            Shape::Never => ts.never(),
            Shape::Literal(text) => ts.literal(text),
            Shape::Array(item) => ts.array(self.ty(item)),
            Shape::Tuple(items) => ts.tuple(items.iter().map(|item| self.ty(item))),
            Shape::Record(value) => {
                ts.type_literal([ts.index_signature(Ident("key"), ts.string(), self.ty(value))])
            }
            Shape::Object(object) => self.object(None, object),
            Shape::Union(members) | Shape::Untagged(members) => {
                ts.union(members.iter().map(|member| self.ty(member)))
            }
            Shape::Tagged { tag, variants } => ts.union(
                variants.iter().map(|variant| self.object(Some((*tag, variant)), &variant.object)),
            ),
            Shape::Parameter(index) => ts.reference(Ident(self.named.parameters[*index]), []),
            Shape::Reference(named, arguments) => self.reference(named(), arguments),
        }
    }

    /// An object's type, like `{ title: string }`.
    ///
    /// With `#[serde(flatten)]` it's `$flatten.Output<{ title: string }, [$.app.Other]>`.
    fn object(&mut self, tag: Option<(&str, &Variant)>, object: &Object) -> TSType<'a> {
        let ts = self.file.ts;
        let flattened: Vec<_> = match object.rest {
            Rest::Flattened(shapes) => shapes.iter().map(|shape| self.ty(shape)).collect(),
            Rest::Ignored | Rest::Rejected => Vec::new(),
        };

        // a `never` has no value, so an object that flattens one has none either
        if flattened.iter().any(|ty| matches!(ty, TSType::TSNeverKeyword(_))) {
            return ts.never();
        }

        // the tag goes first, like `kind: "Added"`
        let mut properties = Vec::new();
        if let Some((tag, variant)) = tag {
            self.file.origin(self.key(tag), variant.location);
            let name = ts.literal(variant.name);
            properties.push(ts.property(SPAN, tag, Optionality::Required, name));
        }
        properties.extend(self.properties(object.properties));

        // an empty type literal is `{}`, which takes any value but `null` and `undefined`
        let declared = match properties.is_empty() {
            true => ts.object(),
            false => ts.type_literal(properties),
        };

        if flattened.is_empty() {
            return declared;
        }
        let merge = match self.named.direction {
            Direction::Input => "Input",
            Direction::Output => "Output",
        };
        self.file.utility(Utility::Flatten, merge, [declared, ts.tuple(flattened)])
    }

    /// An object's properties, like `title: string`.
    fn properties(&mut self, properties: &[Property]) -> Vec<TSSignature<'a>> {
        let ts = self.file.ts;
        let signatures = properties.iter().map(|property| {
            let docs = self.file.comments.jsdoc(property.docs);
            let name = self.key(property.key);
            self.file.origin(name.clone(), property.location);

            // name the `title` in `{ Added: { title: string } }` as `Added:title`
            let outer = mem::replace(&mut self.name, name);
            let ty = self.ty(&property.shape);
            self.name = outer;

            ts.property(docs, property.key, property.optionality, ty)
        });
        signatures.collect()
    }

    /// The name of `key` in what's printing, as in [`Origins`].
    fn key(&self, key: &str) -> String {
        format!("{}:{key}", self.name)
    }

    /// `$.app.foo.Bar<...>`, or `$.app.foo.Bar.Input<...>` for an input.
    fn reference(&mut self, referenced: &Named, arguments: &[Shape]) -> TSType<'a> {
        let ts = self.file.ts;
        ts.qualified(TYPES, path(referenced), arguments.iter().map(|argument| self.ty(argument)))
    }
}

/// Where TypeScript finds `named`, like `app.foo.Bar`, or `app.foo.Bar.Input` for an input.
fn path(named: &Named) -> Vec<&'static str> {
    let input = (named.direction == Direction::Input).then_some(INPUT.0);
    let mut path = named.module();
    path.push(named.name);
    path.extend(input);
    path
}
