//! TypeScript declarations for Rust types.
//!
//! Every helper and import taba adds starts with `$`, which no Rust name can hold.

use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
    fmt::{self, Write},
    iter,
    panic::Location,
};

use taba::{
    __private::typescript::{Direction, Named, Object, Rest, Shape},
    Input, Output,
};
use taba_rolldown::oxc::{
    allocator::{Allocator, GetAllocator, Vec as ArenaVec},
    ast::{
        Comment, CommentContent, CommentKind, CommentPosition,
        ast::{
            BindingIdentifier, CommentNewlines, Declaration, ExportSpecifier, IdentifierReference,
            ImportDeclarationSpecifier, ImportOrExportKind, ModuleExportName, Program, Statement,
            StringLiteral, TSNamespaceDeclarationBody, TSNamespaceDeclarationKind, TSType,
            TSTypeParameter, TSTypeParameterDeclaration,
        },
        builder::AstBuilder,
    },
    ast_visit::{Visit, VisitMut},
    codegen::Codegen,
    parser::Parser,
    span::{SPAN, SourceType, Span},
};

use self::ts::{Ident, Ts};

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
const INPUT: &str = "Input";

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
        modules.filter_map(|types| printer.module(types)).collect()
    }
}

impl fmt::Display for Declarations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let allocator = Allocator::default();
        let ast = AstBuilder::new(&allocator);
        let mut printer = Printer::new(&ast);
        let modules = self.modules(&mut printer);
        let import = printer.import_self();
        f.write_str(&Codegen::new().build(&printer.program([import], modules)).code)
    }
}

/// The aliases in `used`, and every alias they need, from `prelude.d.ts`.
///
/// A linter flags a private alias that a `.ts` file never uses.
fn prelude<'a>(allocator: &'a Allocator, used: &BTreeSet<Ident>) -> Vec<Statement<'a>> {
    let source = include_str!("prelude.d.ts");
    let mut program = Parser::new(allocator, source, SourceType::d_ts()).parse().program;
    SpanZeroer.visit_program(&mut program);
    let aliases = program.body;
    let mut prelude = Prelude { aliases: &aliases, reached: BTreeSet::new() };
    for &Ident(name) in used {
        prelude.reach(name);
    }
    let reached = prelude.reached;
    aliases
        .into_iter()
        .filter(|alias| alias_name(alias).is_some_and(|name| reached.contains(name)))
        .collect()
}

/// Puts every span at [`SPAN`], where no [comment](Comments) is attached.
struct SpanZeroer;

impl VisitMut<'_> for SpanZeroer {
    fn visit_span(&mut self, it: &mut Span) {
        *it = SPAN;
    }
}

/// The prelude's aliases, and the ones a file reaches.
struct Prelude<'p, 'a> {
    aliases: &'p [Statement<'a>],
    reached: BTreeSet<&'a str>,
}

impl<'a> Prelude<'_, 'a> {
    /// Reaches the alias called `name`, if there is one, then each alias it names.
    fn reach(&mut self, name: &'a str) {
        let aliases = self.aliases;
        let alias = aliases.iter().find(|alias| alias_name(alias) == Some(name));
        if let Some(alias) = alias
            && self.reached.insert(name)
        {
            self.visit_statement(alias);
        }
    }
}

impl<'a> Visit<'a> for Prelude<'_, 'a> {
    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        self.reach(it.name.as_str());
    }
}

/// The name `statement` declares, if it's a type alias.
fn alias_name<'a>(statement: &Statement<'a>) -> Option<&'a str> {
    match statement {
        Statement::TSTypeAliasDeclaration(alias) => Some(alias.id.name.as_str()),
        _ => None,
    }
}

/// `export type { app, serde_json };` for `namespaces`.
fn export_types<'a>(ast: &AstBuilder<'a>, namespaces: &BTreeSet<&'static str>) -> Statement<'a> {
    let specifiers = namespaces.iter().map(|&namespace| {
        let local = ModuleExportName::new_identifier_reference(SPAN, namespace, ast);
        let exported = ModuleExportName::new_identifier_name(SPAN, namespace, ast);
        ExportSpecifier::new(SPAN, local, exported, ImportOrExportKind::Value, ast)
    });
    let specifiers = ArenaVec::from_iter_in(specifiers, ast);
    Statement::new_export_named_declaration(SPAN, specifiers, ImportOrExportKind::Type, ast)
}

/// The program's source text, written only to hold its comments.
///
/// Oxc prints each comment from this text, before the node starting at its `attached_to`.
#[derive(Default)]
struct Comments {
    source: String,
    comments: Vec<Comment>,
    end: Option<String>,
}

impl Comments {
    /// The span of a node led by the doc comment `docs`.
    fn jsdoc(&mut self, docs: &[&str]) -> Span {
        let text = text(docs);
        let kind = match &text {
            text if text.is_empty() => return SPAN,
            text if text.contains('\n') => CommentKind::MultiLineBlock,
            _ => CommentKind::SingleLineBlock,
        };
        self.leading(jsdoc(&text), kind, CommentContent::Jsdoc)
    }

    /// Ends the program with `comment`, after its last statement.
    fn end(&mut self, comment: &str) {
        self.end = Some(comment.to_owned());
    }

    /// A program of `body`, with these comments.
    fn program<'a>(
        mut self,
        ast: &AstBuilder<'a>,
        source_type: SourceType,
        body: impl IntoIterator<Item = Statement<'a>>,
    ) -> Program<'a> {
        if let Some(end) = self.end.take() {
            self.leading(end, CommentKind::Line, CommentContent::None);
        }
        let source = ast.allocator().alloc_str(&self.source);
        let comments = ArenaVec::from_iter_in(self.comments, ast);
        let body = ArenaVec::from_iter_in(body, ast);
        let span = Span::new(0, source.len() as u32);
        Program::new(span, source_type, source, comments, None, [], body, ast)
    }

    fn leading(
        &mut self,
        comment: impl fmt::Display,
        kind: CommentKind,
        content: CommentContent,
    ) -> Span {
        let start = self.source.len() as u32;
        self.source.push_str(&comment.to_string());
        let end = self.source.len() as u32;
        self.comments.push(Comment {
            span: Span::new(start, end),
            attached_to: end,
            kind,
            position: CommentPosition::Leading,
            newlines: CommentNewlines::Trailing,
            content,
        });
        Span::empty(end)
    }
}

/// A doc comment's text from its `#[doc]` values.
///
/// Only strip the first space, otherwise we mess with code block indentations.
fn text(docs: &[&str]) -> String {
    let lines: Vec<_> = docs.iter().map(|line| line.strip_prefix(' ').unwrap_or(line)).collect();
    lines.join("\n").trim().to_owned()
}

fn jsdoc(text: &str) -> impl fmt::Display {
    fmt::from_fn(move |f| {
        if !text.contains('\n') {
            return write!(f, "/** {} */", escaped(text));
        }
        f.write_str("/**\n")?;
        for line in text.lines() {
            match line {
                "" => f.write_str(" *\n")?,
                line => writeln!(f, " * {}", escaped(line))?,
            }
        }
        f.write_str(" */")
    })
}

/// `text` with a backslash inside each `*/`, which would end the comment.
fn escaped(text: &str) -> impl fmt::Display {
    fmt::from_fn(move |f| {
        let mut last = 0;
        for (index, _) in text.match_indices("*/") {
            f.write_str(&text[last..=index])?;
            f.write_char('\\')?;
            last = index + 1;
        }
        f.write_str(&text[last..])
    })
}

/// A declarations file as it's built, and what every declaration in it shares.
struct Printer<'a> {
    ast: &'a AstBuilder<'a>,
    ts: Ts<'a>,
    comments: Comments,
    origins: Origins,

    /// The prelude aliases its objects with [parts](Rest::Parts) go through.
    prelude: BTreeSet<Ident>,

    /// The namespaces at its top, which its export list names.
    exports: BTreeSet<&'static str>,
}

impl<'a> Printer<'a> {
    fn new(ast: &'a AstBuilder<'a>) -> Self {
        Self {
            ast,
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
        let ast = self.ast;
        let prelude = prelude(ast.allocator(), &self.prelude);
        let exports = (!self.exports.is_empty()).then(|| export_types(ast, &self.exports));
        let statements = imports.into_iter().chain(prelude).chain(body).chain(exports);
        self.comments.program(ast, SourceType::d_ts(), statements)
    }

    /// `import type * as $ from "./taba.js";`, the file importing itself.
    fn import_self(&self) -> Statement<'a> {
        let stem = Declarations::FILE.trim_end_matches(".d.ts");
        self.import_types(&format!("./{stem}.js"))
    }

    /// `import type * as $ from "{specifier}";`.
    fn import_types(&self, specifier: &str) -> Statement<'a> {
        let ast = self.ast;
        let specifier = ast.allocator().alloc_str(specifier);
        let local = BindingIdentifier::new(SPAN, TYPES.0, ast);
        let namespace =
            ImportDeclarationSpecifier::new_import_namespace_specifier(SPAN, local, ast);
        Statement::new_import_declaration(
            SPAN,
            Some(ArenaVec::from_array_in([namespace], ast)),
            StringLiteral::new(SPAN, specifier, None, ast),
            None,
            None,
            ImportOrExportKind::Type,
            ast,
        )
    }

    /// `declare namespace app.foo { ... }`, with a single Rust module's types.
    fn module(&mut self, types: &[&Named]) -> Option<Statement<'a>> {
        let path: Vec<_> = types.first()?.module_path.split("::").map(unraw).collect();
        let (&name, inner) = path.split_first()?;
        let ast = self.ast;
        let declarations = types.iter().map(|named| match named.direction {
            Direction::Output => self.alias(&path, named.name, named),
            Direction::Input => self.input(&path, named),
        });
        let declarations = ArenaVec::from_iter_in(declarations, ast);
        self.exports.insert(name);
        Some(self.namespace(name, inner, declarations, true).into())
    }

    /// `export namespace Foo { export type Input = ...; }`
    fn input(&mut self, path: &[&str], named: &Named) -> Statement<'a> {
        let path = [path, &[named.name]].concat();
        let input = self.alias(&path, INPUT, named);
        self.origin(&path, named, Vec::new());
        let namespace =
            self.namespace(named.name, &[], ArenaVec::from_array_in([input], self.ast), false);
        Statement::new_export_declaration(SPAN, namespace, self.ast)
    }

    /// `export type Foo<T> = ...;`, with `named`'s docs, parameters and shape.
    fn alias(&mut self, path: &[&str], name: &'a str, named: &Named) -> Statement<'a> {
        let ast = self.ast;
        let span = self.comments.jsdoc(named.docs);
        let mut declaring = Declaring::new(self, named);
        let shape = declaring.ty(&named.shape);
        let keys = declaring.keys;
        self.origin(&[path, &[name]].concat(), named, keys);
        let parameters = (!named.parameters.is_empty()).then(|| {
            let parameters = named.parameters.iter().map(|&parameter| {
                let name = BindingIdentifier::new(SPAN, parameter, ast);
                TSTypeParameter::new(SPAN, name, None, None, false, false, false, ast)
            });
            let parameters = ArenaVec::from_iter_in(parameters, ast);
            TSTypeParameterDeclaration::boxed(SPAN, parameters, ast)
        });
        let id = BindingIdentifier::new(SPAN, name, ast);
        let alias =
            Declaration::new_ts_type_alias_declaration(SPAN, id, parameters, shape, false, ast);
        Statement::new_export_declaration(span, alias, ast)
    }

    /// Adds the declaration at `path` and its `keys` as `named`'s.
    ///
    /// An output's alias and its input's namespace share a path, which TypeScript merges.
    fn origin(&mut self, path: &[&str], named: &Named, keys: Vec<&'static Location<'static>>) {
        let Some(name) = named.location else { return };
        let path = path.iter().map(|&segment| segment.to_owned()).collect();
        self.origins.entry(path).or_insert(Origin { name, keys: Vec::new() }).keys.extend(keys);
    }

    /// `namespace foo.bar { ... }`, `name` holding one namespace per segment of `inner`.
    fn namespace(
        &self,
        name: &'a str,
        inner: &[&'a str],
        body: ArenaVec<'a, Statement<'a>>,
        declare: bool,
    ) -> Declaration<'a> {
        let ast = self.ast;
        let kind = TSNamespaceDeclarationKind::Namespace;
        let block = TSNamespaceDeclarationBody::new_ts_module_block(SPAN, [], body, ast);
        let body = inner.iter().rev().fold(block, |body, &segment| {
            let id = BindingIdentifier::new(SPAN, segment, ast);
            TSNamespaceDeclarationBody::new_ts_namespace_declaration(
                SPAN, id, body, kind, false, ast,
            )
        });
        let id = BindingIdentifier::new(SPAN, name, ast);
        Declaration::new_ts_namespace_declaration(SPAN, id, body, kind, declare, ast)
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
        let input = (referenced.direction == Direction::Input).then_some(INPUT);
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
