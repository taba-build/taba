//! TypeScript declarations for Rust types.
//!
//! Every helper and import taba adds starts with `$`, which no Rust name can hold.

use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    fmt, iter,
    panic::Location,
};

use taba::{
    __private::typescript::{Direction, Named, Object, Rest, Shape},
    Input, Output,
};
use taba_rolldown::oxc::{
    allocator::Allocator,
    ast::{
        ast::{Program, Statement, TSType},
        builder::AstBuilder,
    },
    codegen::Codegen,
    span::{SPAN, SourceType},
};

use self::ts::{Comments, Ident, Ts};

#[cfg(feature = "test")]
pub(crate) mod cases;
pub(crate) mod client;
mod ts;

/// Each declared path in a file, like `app.shop.Buy.Input`, and its [`Origin`].
type Origins = BTreeMap<Vec<String>, Origin>;

/// Where a declaration's name and keys are in the Rust source.
struct Origin {
    name: &'static Location<'static>,

    /// One per property key, in print order.
    keys: Vec<&'static Location<'static>>,
}

/// The member of an input's namespace that declares it, like `Foo.Input`.
const INPUT: Ident = Ident("Input");

/// The prelude alias for an input object with [parts](Rest::Parts).
const INPUT_WITH_PARTS: Ident = Ident("$InputWithParts");

/// The prelude alias for an output object with [parts](Rest::Parts).
const OUTPUT_WITH_PARTS: Ident = Ident("$OutputWithParts");

/// The namespace a file imports the declared types as, like `$.app.Foo`.
const TYPES: Ident = Ident("$");

/// A TypeScript module declaring Rust types.
///
/// `Foo` is what `serde_json` writes for `Foo`, and `Foo.Input` is what it reads as `Foo`.
///
/// Crates are top-level namespaces, so one named for a TypeScript reserved word, like
/// `default`, can't be declared.
#[derive(Debug, Default)]
pub struct Declarations {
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
    /// The file to write the module as, since it imports itself by that name.
    pub const FILE: &'static str = "taba.d.ts";

    /// A module declaring no types.
    pub fn new() -> Self {
        Self::default()
    }

    /// Declares what TypeScript needs to describe `T` as `serde_json` **writes** it.
    pub fn output<T: Output + ?Sized>(mut self) -> Self {
        self.add(&T::__SHAPE);
        self
    }

    /// Declares what TypeScript needs to describe `T` as `serde_json` **reads** it.
    pub fn input<T: Input>(mut self) -> Self {
        self.add(&T::__SHAPE);
        self
    }

    /// [`output`](Self::output) and [`input`](Self::input).
    pub fn both<T: Output + Input>(self) -> Self {
        self.output::<T>().input::<T>()
    }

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
            Shape::Array(item) | Shape::Record(item) => self.add(item),
            Shape::Tuple(items) | Shape::Union(items) => self.add_all(*items),
            Shape::Object(object) => {
                let shapes = object.properties.iter().map(|property| &property.shape);
                self.add_all(shapes);
                if let Rest::Parts(parts) = object.rest {
                    self.add_all(parts);
                }
            }
            Shape::Boolean
            | Shape::Number
            | Shape::String
            | Shape::Null
            | Shape::Never
            | Shape::Literal(_)
            | Shape::Parameter(_) => {}
        }
    }

    fn add_all<'s>(&mut self, shapes: impl IntoIterator<Item = &'s Shape>) {
        for shape in shapes {
            self.add(shape);
        }
    }

    /// `declare namespace app.foo { ... }` for each module's types, in `printer`'s file.
    fn modules<'a>(&self, printer: &mut Printer<'a>) -> Vec<Statement<'a>> {
        let types: Vec<_> = self.types.iter().map(|declared| declared.0).collect();
        let modules = types.chunk_by(|first, second| first.module_path == second.module_path);
        modules.map(|types| printer.module(types)).collect()
    }
}

impl fmt::Display for Declarations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let allocator = Allocator::default();
        let ast = AstBuilder::new(&allocator);
        let mut printer = Printer::new(&ast);
        let import = printer.import_self();
        let modules = self.modules(&mut printer);
        f.write_str(&Codegen::new().build(&printer.program([import], modules)).code)
    }
}

/// A declarations file as it's built, and what every declaration in it shares.
struct Printer<'a> {
    ts: Ts<'a>,
    comments: Comments,
    origins: Origins,

    /// The prelude aliases its objects with [parts](Rest::Parts) go through.
    prelude: BTreeSet<Ident>,

    /// The namespaces at its top, which its export list names.
    exports: BTreeSet<Ident>,
}

impl<'a> Printer<'a> {
    fn new(ast: &'a AstBuilder<'a>) -> Self {
        Self {
            ts: Ts::new(ast),
            comments: Comments::default(),
            origins: Origins::new(),
            prelude: BTreeSet::new(),
            exports: BTreeSet::new(),
        }
    }

    /// The finished file, holding `imports`, the prelude it uses, `body`, then its export list.
    fn program(
        self,
        imports: impl IntoIterator<Item = Statement<'a>>,
        body: Vec<Statement<'a>>,
    ) -> Program<'a> {
        let ts = self.ts;
        let prelude = ts.prelude(&self.prelude);
        let exports = (!self.exports.is_empty()).then(|| ts.export_type(self.exports));
        let statements = imports.into_iter().chain(prelude).chain(body).chain(exports);
        ts.program(SourceType::d_ts(), self.comments, statements)
    }

    /// `import type * as $ from "./taba.js";`, the file importing itself.
    fn import_self(&self) -> Statement<'a> {
        let stem = Declarations::FILE.trim_end_matches(".d.ts");
        self.import_types(&format!("./{stem}.js"))
    }

    /// `import type * as $ from "{specifier}";`.
    fn import_types(&self, specifier: &str) -> Statement<'a> {
        let ts = self.ts;
        ts.import_type([ts.namespace_import(TYPES)], specifier)
    }

    /// `declare namespace app.foo { ... }`, with a single Rust module's types.
    fn module(&mut self, types: &[&Named]) -> Statement<'a> {
        let ts = self.ts;
        let path: Vec<_> = types[0].module_path.split("::").map(unraw).collect();
        let name = Ident(path[0]);
        self.exports.insert(name);
        let declarations = types.iter().map(|named| match named.direction {
            Direction::Output => self.alias(&path, Ident(named.name), named),
            Direction::Input => self.input(&path, named),
        });
        ts.declare_namespace(name, &path[1..], declarations).into()
    }

    /// `export namespace Foo { export type Input = ...; }`
    fn input(&mut self, path: &[&str], named: &Named) -> Statement<'a> {
        let ts = self.ts;
        let path = [path, &[named.name]].concat();
        let input = self.alias(&path, INPUT, named);
        self.origin(&path, named, Vec::new());
        ts.export(SPAN, ts.namespace(Ident(named.name), [input]))
    }

    /// `export type Foo<T> = ...;`, with `named`'s docs, parameters and shape.
    fn alias(&mut self, path: &[&str], name: Ident, named: &Named) -> Statement<'a> {
        let ts = self.ts;
        let span = self.comments.jsdoc(named.docs);
        let mut declaring = Declaring::new(self, named);
        let ty = declaring.ty(&named.shape);
        let keys = declaring.keys;
        self.origin(&[path, &[name.0]].concat(), named, keys);
        let parameters = named.parameters.iter().map(|&parameter| Ident(parameter));
        ts.export(span, ts.type_alias(name, parameters, ty))
    }

    /// Adds the declaration at `path` and its `keys` as `named`'s.
    ///
    /// An output's alias and its input's namespace share a path, which TypeScript merges.
    fn origin(&mut self, path: &[&str], named: &Named, keys: Vec<&'static Location<'static>>) {
        let Some(name) = named.location else { return };
        let path = path.iter().map(|&segment| segment.to_owned()).collect();
        self.origins.entry(path).or_insert(Origin { name, keys: Vec::new() }).keys.extend(keys);
    }
}

/// One type's declaration, whose parameters and direction decide how its shapes print.
struct Declaring<'p, 'a> {
    file: &'p mut Printer<'a>,
    named: &'p Named,

    /// Its [`Origin::keys`].
    keys: Vec<&'static Location<'static>>,
}

impl<'p, 'a> Declaring<'p, 'a> {
    fn new(file: &'p mut Printer<'a>, named: &'p Named) -> Self {
        Self { file, named, keys: Vec::new() }
    }

    fn ty(&mut self, shape: &Shape) -> TSType<'a> {
        let ts = self.file.ts;
        match shape {
            Shape::Boolean => ts.boolean(),
            Shape::Number => ts.number(),
            Shape::String => ts.string(),
            Shape::Null => ts.null(),
            Shape::Never => ts.never(),
            Shape::Literal(text) => ts.literal(text),
            Shape::Array(item) => ts.array(self.ty(item)),
            Shape::Tuple(items) => ts.tuple(items.iter().map(|item| self.ty(item))),
            Shape::Record(value) => {
                ts.type_literal([ts.index_signature(Ident("key"), ts.string(), self.ty(value))])
            }
            Shape::Object(object) => self.object(object),
            Shape::Union(members) => self.union(members),
            Shape::Parameter(index) => ts.reference(Ident(self.named.parameters[*index]), []),
            Shape::Reference(named, arguments) => self.reference(named(), arguments),
        }
    }

    /// `{ ... }`, or `$OutputWithParts<{ ... }, [...]>` with [parts](Rest::Parts).
    fn object(&mut self, object: &Object) -> TSType<'a> {
        let ts = self.file.ts;
        let properties = object.properties.iter().map(|property| {
            let docs = self.file.comments.jsdoc(property.docs);
            self.keys.push(property.location);
            ts.property(docs, property.key, property.optionality, self.ty(&property.shape))
        });

        // an empty type literal is `{}`, which takes any value but `null` and `undefined`
        let declared = match object.properties.is_empty() {
            true => ts.object(),
            false => ts.type_literal(properties),
        };

        let Rest::Parts(parts) = object.rest else {
            return declared;
        };
        let parts = ts.tuple(parts.iter().map(|part| self.ty(part)));
        let merge = match self.named.direction {
            Direction::Input => INPUT_WITH_PARTS,
            Direction::Output => OUTPUT_WITH_PARTS,
        };
        self.file.prelude.insert(merge);
        ts.reference(merge, [declared, parts])
    }

    fn union(&mut self, members: &[Shape]) -> TSType<'a> {
        let ts = self.file.ts;
        let mut members = flat(members);

        // so `A | $OutputWithParts<{ kind: "B" }, [never]>` prints as `A`
        members.retain(|member| !is_never(member));

        // so `Option<Option<T>>` prints as `T | null`
        members.dedup_by(|a, b| matches!((a, b), (Shape::Null, Shape::Null)));

        ts.union(members.into_iter().map(|member| self.ty(member)))
    }

    /// `$.app.foo.Bar`, then `.Input` for an input, then its arguments.
    fn reference(&mut self, referenced: &Named, arguments: &[Shape]) -> TSType<'a> {
        let ts = self.file.ts;
        let input = (referenced.direction == Direction::Input).then_some(INPUT.0);
        let segments = referenced.module_path.split("::").map(unraw);
        let path = segments.chain(iter::once(referenced.name)).chain(input);
        ts.qualified(TYPES, path, arguments.iter().map(|argument| self.ty(argument)))
    }
}

/// A union's `members`, with an inner union's own members in its place.
fn flat(members: &[Shape]) -> Vec<&Shape> {
    let mut shapes = vec![];
    for member in members {
        match member {
            Shape::Union(inner) => shapes.extend(flat(inner)),
            member => shapes.push(member),
        }
    }
    shapes
}

/// Whether `shape` is `never`, or an object with a `never` part.
///
/// An object's parts are intersected, so one `never` part makes the whole object `never`.
fn is_never(shape: &Shape) -> bool {
    match shape {
        Shape::Never => true,
        Shape::Object(Object { rest: Rest::Parts(parts), .. }) => parts.iter().any(is_never),
        _ => false,
    }
}

/// Strip the raw identifier prefix.
fn unraw(segment: &str) -> &str {
    segment.strip_prefix("r#").unwrap_or(segment)
}
