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

/// The prelude's namespace, with a `$` so it can't clash with a crate's.
const PRELUDE: Ident = Ident("$prelude");

/// The prelude's alias for an input with [parts](Rest::Parts).
const PRELUDE_INPUT_WITH_PARTS: Ident = Ident("InputWithParts");

/// The prelude's alias for an output with [parts](Rest::Parts).
const PRELUDE_OUTPUT_WITH_PARTS: Ident = Ident("OutputWithParts");

/// The namespace a file imports the declared types as, like `$.app.Foo`.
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
            Shape::AllowPrecisionLoss(item) | Shape::Array(item) | Shape::Record(item) => {
                self.add(item)
            }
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
        if let Rest::Parts(parts) = object.rest {
            self.add_all(parts);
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

/// A declarations file as it's built, and what every declaration in it shares.
struct Printer<'a> {
    ts: Ts<'a>,
    comments: Comments,
    origins: Origins,

    /// The prelude aliases its objects with [parts](Rest::Parts) go through.
    prelude: BTreeSet<Ident<'static>>,
}

impl<'a> Printer<'a> {
    fn new(ts: Ts<'a>) -> Self {
        Self {
            ts,
            comments: Comments::default(),
            origins: Origins::new(),
            prelude: BTreeSet::new(),
        }
    }

    /// The finished file, holding `imports`, the prelude it uses, then `body`.
    fn finish(
        self,
        imports: impl IntoIterator<Item = Statement<'a>>,
        body: Vec<Statement<'a>>,
    ) -> DeclarationsFile<'a> {
        let ts = self.ts;
        let prelude = ts.prelude(&self.prelude);
        let prelude =
            (!prelude.is_empty()).then(|| ts.declare_namespace(PRELUDE, &[], prelude).into());
        let statements = imports.into_iter().chain(prelude).chain(body);
        let program = ts.program(SourceType::d_ts(), self.comments, statements);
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
            Shape::AllowPrecisionLoss(shape) => self.ty(shape),
            Shape::String => ts.string(),
            Shape::Null => ts.null(),
            Shape::Never => ts.never(),
            Shape::Literal(text) => ts.literal(text),
            Shape::Array(item) => ts.array(self.ty(item)),
            Shape::Tuple(items) => ts.tuple(items.iter().map(|item| self.ty(item))),
            Shape::Record(value) => {
                ts.type_literal([ts.index_signature(Ident("key"), ts.string(), self.ty(value))])
            }
            Shape::Object(object) => {
                let properties = self.properties(object.properties);
                self.object(properties, &object.rest)
            }
            Shape::Union(members) | Shape::Untagged(members) => self.union(members),
            Shape::Tagged { tag, variants } => self.tagged(tag, variants),
            Shape::Parameter(index) => ts.reference(Ident(self.named.parameters[*index]), []),
            Shape::Reference(named, arguments) => self.reference(named(), arguments),
        }
    }

    /// `{ ... }`, or `$prelude.OutputWithParts<{ ... }, [...]>` with [parts](Rest::Parts).
    fn object(&mut self, properties: Vec<TSSignature<'a>>, rest: &Rest) -> TSType<'a> {
        let ts = self.file.ts;

        // an empty type literal is `{}`, which takes any value but `null` and `undefined`
        let declared = match properties.is_empty() {
            true => ts.object(),
            false => ts.type_literal(properties),
        };

        let Rest::Parts(parts) = rest else {
            return declared;
        };
        let parts = ts.tuple(parts.iter().map(|part| self.ty(part)));
        let merge = match self.named.direction {
            Direction::Input => PRELUDE_INPUT_WITH_PARTS,
            Direction::Output => PRELUDE_OUTPUT_WITH_PARTS,
        };
        self.file.prelude.insert(merge);
        ts.qualified(PRELUDE, [merge.0], [declared, parts])
    }

    fn properties(&mut self, properties: &[Property]) -> Vec<TSSignature<'a>> {
        let ts = self.file.ts;
        let signatures = properties.iter().map(|property| {
            let docs = self.file.comments.jsdoc(property.docs);
            let name = self.key(property.key);
            self.file.origin(name.clone(), property.location);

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

    fn union(&mut self, members: &[Shape]) -> TSType<'a> {
        let ts = self.file.ts;
        let mut members = flat(members);

        // so `T | never` prints as `T`
        members.retain(|member| !is_never(member));

        // so `Option<Option<T>>` prints as `T | null`
        members.dedup_by(|a, b| matches!((a, b), (Shape::Null, Shape::Null)));

        ts.union(members.into_iter().map(|member| self.ty(member)))
    }

    /// `{ kind: "A", ... } | { kind: "B", ... }`
    fn tagged(&mut self, tag: &str, variants: &[Variant]) -> TSType<'a> {
        let ts = self.file.ts;

        // so `A | $prelude.OutputWithParts<{ kind: "B" }, [never]>` prints as `A`
        let variants = variants.iter().filter(|variant| !has_never_part(&variant.object));

        ts.union(variants.map(|variant| {
            self.file.origin(self.key(tag), variant.location);
            let name = ts.literal(variant.name);
            let mut properties = vec![ts.property(SPAN, tag, Optionality::Required, name)];
            properties.extend(self.properties(variant.object.properties));
            self.object(properties, &variant.object.rest)
        }))
    }

    /// `$.app.foo.Bar`, then `.Input` for an input, then its arguments.
    fn reference(&mut self, referenced: &Named, arguments: &[Shape]) -> TSType<'a> {
        let ts = self.file.ts;
        ts.qualified(TYPES, path(referenced), arguments.iter().map(|argument| self.ty(argument)))
    }
}

/// `named`'s namespaces and name, like `app.foo.Bar`, then `.Input` for an input.
fn path(named: &Named) -> Vec<&'static str> {
    let input = (named.direction == Direction::Input).then_some(INPUT.0);
    let mut path = named.module();
    path.push(named.name);
    path.extend(input);
    path
}

/// A union's `members`, with an inner union's own members in its place.
fn flat(members: &[Shape]) -> Vec<&Shape> {
    let mut shapes = vec![];
    for member in members {
        match member {
            Shape::Union(inner) | Shape::AllowPrecisionLoss(Shape::Union(inner)) => {
                shapes.extend(flat(inner))
            }
            member => shapes.push(member),
        }
    }
    shapes
}

/// Whether `shape` is `never`, or an object with a `never` part.
fn is_never(shape: &Shape) -> bool {
    match shape {
        Shape::Never => true,
        Shape::Object(object) => has_never_part(object),
        Shape::AllowPrecisionLoss(shape) => is_never(shape),
        _ => false,
    }
}

/// Parts are intersected, so one `never` part makes the whole object `never`.
fn has_never_part(object: &Object) -> bool {
    matches!(object.rest, Rest::Parts(parts) if parts.iter().any(is_never))
}
