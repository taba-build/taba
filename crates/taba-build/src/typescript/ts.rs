//! TypeScript syntax, one method per form.

use std::{
    collections::BTreeSet,
    fmt::{self, Write},
};

use taba::__private::typescript::Optionality;
use taba_rolldown::oxc::{
    allocator::{Allocator, GetAllocator, Vec as ArenaVec},
    ast::{
        Comment, CommentContent, CommentKind, CommentPosition,
        ast::{
            Argument, ArrowFunctionBody, BindingIdentifier, BindingPattern, CommentNewlines,
            Declaration, ExportDefaultDeclarationKind, ExportSpecifier, Expression,
            FormalParameter, FormalParameterKind, FormalParameters, FunctionType, IdentifierName,
            IdentifierReference, ImportDeclarationSpecifier, ImportOrExportKind, ModuleExportName,
            Program, PropertyKey, Statement, StringLiteral, TSImportTypeQualifier,
            TSIndexSignatureName, TSLiteral, TSNamespaceDeclarationBody,
            TSNamespaceDeclarationKind, TSSignature, TSTupleElement, TSType, TSTypeAnnotation,
            TSTypeName, TSTypeParameter, TSTypeParameterDeclaration, TSTypeParameterInstantiation,
            TSTypeQueryExprName, VariableDeclarationKind, VariableDeclarator,
        },
        builder::AstBuilder,
    },
    ast_visit::{Visit, VisitMut},
    parser::Parser,
    span::{SPAN, SourceType, Span},
    syntax::{identifier::is_identifier_name_patched, keyword::is_reserved_keyword},
};

/// A name JavaScript can bind or read.
///
/// A name taba can refuse goes through [`new`](Self::new), and tsc checks the rest.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Ident<'a>(pub(super) &'a str);

impl<'a> Ident<'a> {
    /// `name`, unless a module can't bind it.
    pub(super) fn new(name: &'a str) -> Option<Self> {
        // every module runs in strict mode, which can't bind these either
        let strict = matches!(name, "eval" | "arguments");
        let bindable = is_identifier_name_patched(name) && !is_reserved_keyword(name) && !strict;
        bindable.then_some(Self(name))
    }
}

/// Builds each form from its parts, in the order TypeScript prints them.
#[derive(Clone, Copy)]
pub(super) struct Ts<'a> {
    ast: &'a AstBuilder<'a>,
}

impl<'a> Ts<'a> {
    pub(super) fn new(allocator: &'a Allocator) -> Self {
        Self { ast: allocator.alloc(AstBuilder::new(allocator)) }
    }

    /// `body`, with the JSDoc in `comments`.
    pub(super) fn program(
        self,
        source_type: SourceType,
        comments: Comments,
        body: impl IntoIterator<Item = Statement<'a>>,
    ) -> Program<'a> {
        let source = self.text(&comments.source);
        let comments = ArenaVec::from_iter_in(comments.comments, self.ast);
        let body = ArenaVec::from_iter_in(body, self.ast);
        Program::new(SPAN, source_type, source, comments, None, [], body, self.ast)
    }

    /// The aliases in `used`, and every alias they need, from `prelude.d.ts`.
    ///
    /// A linter flags a private alias that a `.ts` file never uses.
    pub(super) fn prelude(self, used: &BTreeSet<Ident<'a>>) -> Vec<Statement<'a>> {
        let allocator = self.ast.allocator();
        let source = include_str!("../prelude.d.ts");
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

    /// `import { specifiers } from "source";`
    pub(super) fn import(
        self,
        specifiers: impl IntoIterator<Item = ImportDeclarationSpecifier<'a>>,
        source: &str,
    ) -> Statement<'a> {
        let specifiers = Some(ArenaVec::from_iter_in(specifiers, self.ast));
        let source = StringLiteral::new(SPAN, self.text(source), None, self.ast);
        let kind = ImportOrExportKind::Value;
        Statement::new_import_declaration(SPAN, specifiers, source, None, None, kind, self.ast)
    }

    /// `import type { specifiers } from "source";`
    ///
    /// A [namespace import](Self::namespace_import) prints without the braces.
    pub(super) fn import_type(
        self,
        specifiers: impl IntoIterator<Item = ImportDeclarationSpecifier<'a>>,
        source: &str,
    ) -> Statement<'a> {
        let specifiers = Some(ArenaVec::from_iter_in(specifiers, self.ast));
        let source = StringLiteral::new(SPAN, self.text(source), None, self.ast);
        let kind = ImportOrExportKind::Type;
        Statement::new_import_declaration(SPAN, specifiers, source, None, None, kind, self.ast)
    }

    /// `imported as local`
    ///
    /// An `imported` that isn't an identifier prints quoted.
    pub(super) fn specifier(
        self,
        imported: &str,
        local: Ident<'a>,
    ) -> ImportDeclarationSpecifier<'a> {
        let imported = self.module_export_name(imported);
        let local = BindingIdentifier::new(SPAN, local.0, self.ast);
        let kind = ImportOrExportKind::Value;
        ImportDeclarationSpecifier::new_import_specifier(SPAN, imported, local, kind, self.ast)
    }

    /// `* as name`
    pub(super) fn namespace_import(self, name: Ident<'a>) -> ImportDeclarationSpecifier<'a> {
        let local = BindingIdentifier::new(SPAN, name.0, self.ast);
        ImportDeclarationSpecifier::new_import_namespace_specifier(SPAN, local, self.ast)
    }

    /// `export declaration`, with the JSDoc that attaches at `docs`.
    pub(super) fn export(self, docs: Span, declaration: Declaration<'a>) -> Statement<'a> {
        Statement::new_export_declaration(docs, declaration, self.ast)
    }

    /// `export default expression;`
    pub(super) fn export_default(self, expression: Expression<'a>) -> Statement<'a> {
        let declaration = ExportDefaultDeclarationKind::from(expression);
        Statement::new_export_default_declaration(SPAN, declaration, self.ast)
    }

    /// `export type { names };`
    pub(super) fn export_type(self, names: impl IntoIterator<Item = Ident<'a>>) -> Statement<'a> {
        let specifiers = names.into_iter().map(|name| {
            let local = ModuleExportName::new_identifier_reference(SPAN, name.0, self.ast);
            let exported = ModuleExportName::new_identifier_name(SPAN, name.0, self.ast);
            ExportSpecifier::new(SPAN, local, exported, ImportOrExportKind::Value, self.ast)
        });
        let specifiers = ArenaVec::from_iter_in(specifiers, self.ast);
        let kind = ImportOrExportKind::Type;
        Statement::new_export_named_declaration(SPAN, specifiers, kind, self.ast)
    }

    /// `export { local as exported } from "source";`
    ///
    /// An `exported` that isn't an identifier prints quoted.
    pub(super) fn export_from(
        self,
        names: impl IntoIterator<Item = (Ident<'a>, impl AsRef<str>)>,
        source: &str,
    ) -> Statement<'a> {
        let specifiers = names.into_iter().map(|(local, exported)| {
            let local = ModuleExportName::new_identifier_name(SPAN, local.0, self.ast);
            let exported = self.module_export_name(exported.as_ref());
            ExportSpecifier::new(SPAN, local, exported, ImportOrExportKind::Value, self.ast)
        });

        let specifiers = ArenaVec::from_iter_in(specifiers, self.ast);
        let source = StringLiteral::new(SPAN, self.text(source), None, self.ast);
        let kind = ImportOrExportKind::Value;
        Statement::new_export_from_declaration(SPAN, specifiers, source, kind, None, self.ast)
    }

    /// `const name = value;`
    pub(super) fn constant(self, name: Ident<'a>, value: Expression<'a>) -> Declaration<'a> {
        let name = BindingPattern::new_binding_identifier(SPAN, name.0, self.ast);
        let declarator = VariableDeclarator::new(SPAN, name, None, Some(value), false, self.ast);
        let kind = VariableDeclarationKind::Const;
        Declaration::new_variable_declaration(SPAN, kind, [declarator], false, self.ast)
    }

    /// `declare const name: ty;`
    pub(super) fn declare_constant(self, name: Ident<'a>, ty: TSType<'a>) -> Declaration<'a> {
        let name = BindingPattern::new_binding_identifier(SPAN, name.0, self.ast);
        let ty = Some(TSTypeAnnotation::boxed(SPAN, ty, self.ast));
        let declarator = VariableDeclarator::new(SPAN, name, ty, None, false, self.ast);
        let kind = VariableDeclarationKind::Const;
        Declaration::new_variable_declaration(SPAN, kind, [declarator], true, self.ast)
    }

    /// `declare function name(parameters): returned;`
    pub(super) fn declare_function(
        self,
        name: Ident<'a>,
        parameters: impl IntoIterator<Item = FormalParameter<'a>>,
        returned: TSType<'a>,
    ) -> Declaration<'a> {
        let name = BindingIdentifier::new(SPAN, name.0, self.ast);
        let parameters = ArenaVec::from_iter_in(parameters, self.ast);
        let kind = FormalParameterKind::FormalParameter;
        let parameters = FormalParameters::boxed(SPAN, kind, parameters, None, self.ast);
        let returned = TSTypeAnnotation::boxed(SPAN, returned, self.ast);
        let declared = FunctionType::TSDeclareFunction;
        Declaration::new_function_declaration(
            SPAN,
            declared,
            Some(name),
            false,
            false,
            true,
            None,
            None,
            parameters,
            Some(returned),
            None,
            self.ast,
        )
    }

    /// `name?: ty`
    pub(super) fn parameter(
        self,
        name: Ident<'a>,
        optionality: Optionality,
        ty: TSType<'a>,
    ) -> FormalParameter<'a> {
        let name = BindingPattern::new_binding_identifier(SPAN, name.0, self.ast);
        let optional = optionality == Optionality::Optional;
        let ty = Some(TSTypeAnnotation::boxed(SPAN, ty, self.ast));
        FormalParameter::new(SPAN, [], name, ty, None, optional, None, false, false, self.ast)
    }

    /// `type name<parameters> = ty;`
    pub(super) fn type_alias(
        self,
        name: Ident<'a>,
        parameters: impl IntoIterator<Item = Ident<'a>>,
        ty: TSType<'a>,
    ) -> Declaration<'a> {
        let name = BindingIdentifier::new(SPAN, name.0, self.ast);
        let parameters = parameters.into_iter().map(|parameter| {
            let parameter = BindingIdentifier::new(SPAN, parameter.0, self.ast);
            TSTypeParameter::new(SPAN, parameter, None, None, false, false, false, self.ast)
        });
        let parameters = ArenaVec::from_iter_in(parameters, self.ast);
        let parameters = (!parameters.is_empty())
            .then(|| TSTypeParameterDeclaration::boxed(SPAN, parameters, self.ast));
        Declaration::new_ts_type_alias_declaration(SPAN, name, parameters, ty, false, self.ast)
    }

    /// `namespace name { body }`
    pub(super) fn namespace(
        self,
        name: Ident<'a>,
        body: impl IntoIterator<Item = Statement<'a>>,
    ) -> Declaration<'a> {
        let name = BindingIdentifier::new(SPAN, name.0, self.ast);
        let body = ArenaVec::from_iter_in(body, self.ast);
        let body = TSNamespaceDeclarationBody::new_ts_module_block(SPAN, [], body, self.ast);
        let kind = TSNamespaceDeclarationKind::Namespace;
        Declaration::new_ts_namespace_declaration(SPAN, name, body, kind, false, self.ast)
    }

    /// `declare namespace name.inner { body }`
    pub(super) fn declare_namespace(
        self,
        name: Ident<'a>,
        inner: &[&str],
        body: impl IntoIterator<Item = Statement<'a>>,
    ) -> Declaration<'a> {
        let name = BindingIdentifier::new(SPAN, name.0, self.ast);
        let body = ArenaVec::from_iter_in(body, self.ast);
        let block = TSNamespaceDeclarationBody::new_ts_module_block(SPAN, [], body, self.ast);
        let kind = TSNamespaceDeclarationKind::Namespace;
        let body = inner.iter().rev().fold(block, |body, segment| {
            let segment = BindingIdentifier::new(SPAN, self.text(segment), self.ast);
            TSNamespaceDeclarationBody::new_ts_namespace_declaration(
                SPAN, segment, body, kind, false, self.ast,
            )
        });
        Declaration::new_ts_namespace_declaration(SPAN, name, body, kind, true, self.ast)
    }

    /// `(parameters) => body`
    pub(super) fn arrow(
        self,
        parameters: impl IntoIterator<Item = Ident<'a>>,
        body: Expression<'a>,
    ) -> Expression<'a> {
        let parameters = parameters.into_iter().map(|name| {
            let name = BindingPattern::new_binding_identifier(SPAN, name.0, self.ast);
            FormalParameter::new(SPAN, [], name, None, None, false, None, false, false, self.ast)
        });
        let parameters = ArenaVec::from_iter_in(parameters, self.ast);
        let kind = FormalParameterKind::ArrowFormalParameters;
        let parameters = FormalParameters::boxed(SPAN, kind, parameters, None, self.ast);
        let body = ArrowFunctionBody::from(body);
        Expression::new_arrow_function_expression(
            SPAN, false, None, parameters, None, body, self.ast,
        )
    }

    /// `callee(arguments)`
    pub(super) fn call(
        self,
        callee: Expression<'a>,
        arguments: impl IntoIterator<Item = Expression<'a>>,
    ) -> Expression<'a> {
        let arguments = ArenaVec::from_iter_in(arguments.into_iter().map(Argument::from), self.ast);
        Expression::new_call_expression(SPAN, callee, None, arguments, false, self.ast)
    }

    /// `object.property`
    pub(super) fn member(self, object: Expression<'a>, property: Ident<'a>) -> Expression<'a> {
        let property = IdentifierName::new(SPAN, property.0, self.ast);
        Expression::new_static_member_expression(SPAN, object, property, false, self.ast)
    }

    /// `name`
    pub(super) fn name(self, name: Ident<'a>) -> Expression<'a> {
        Expression::new_identifier(SPAN, name.0, self.ast)
    }

    /// `"text"`
    pub(super) fn string_literal(self, text: &str) -> Expression<'a> {
        Expression::new_string_literal(SPAN, self.text(text), None, self.ast)
    }

    /// `null`
    pub(super) fn null_literal(self) -> Expression<'a> {
        Expression::new_null_literal(SPAN, self.ast)
    }

    /// `name<arguments>`
    pub(super) fn reference(
        self,
        name: Ident<'a>,
        arguments: impl IntoIterator<Item = TSType<'a>>,
    ) -> TSType<'a> {
        self.qualified(name, [], arguments)
    }

    /// `root.members<arguments>`
    pub(super) fn qualified<'s>(
        self,
        root: Ident<'a>,
        members: impl IntoIterator<Item = &'s str>,
        arguments: impl IntoIterator<Item = TSType<'a>>,
    ) -> TSType<'a> {
        let root = TSTypeName::new_identifier_reference(SPAN, root.0, self.ast);
        let name = members.into_iter().fold(root, |left, member| {
            let right = IdentifierName::new(SPAN, self.text(member), self.ast);
            TSTypeName::new_qualified_name(SPAN, left, right, self.ast)
        });
        let arguments = ArenaVec::from_iter_in(arguments, self.ast);
        let arguments = (!arguments.is_empty())
            .then(|| TSTypeParameterInstantiation::boxed(SPAN, arguments, self.ast));
        TSType::new_ts_type_reference(SPAN, name, arguments, self.ast)
    }

    /// `boolean`
    pub(super) fn boolean(self) -> TSType<'a> {
        TSType::new_ts_boolean_keyword(SPAN, self.ast)
    }

    /// `number`
    pub(super) fn number(self) -> TSType<'a> {
        TSType::new_ts_number_keyword(SPAN, self.ast)
    }

    /// `string`
    pub(super) fn string(self) -> TSType<'a> {
        TSType::new_ts_string_keyword(SPAN, self.ast)
    }

    /// `null`
    pub(super) fn null(self) -> TSType<'a> {
        TSType::new_ts_null_keyword(SPAN, self.ast)
    }

    /// `never`
    pub(super) fn never(self) -> TSType<'a> {
        TSType::new_ts_never_keyword(SPAN, self.ast)
    }

    /// `object`
    pub(super) fn object(self) -> TSType<'a> {
        TSType::new_ts_object_keyword(SPAN, self.ast)
    }

    /// `void`
    pub(super) fn void(self) -> TSType<'a> {
        TSType::new_ts_void_keyword(SPAN, self.ast)
    }

    /// `undefined`
    pub(super) fn undefined(self) -> TSType<'a> {
        TSType::new_ts_undefined_keyword(SPAN, self.ast)
    }

    /// `"text"`
    pub(super) fn literal(self, text: &str) -> TSType<'a> {
        let literal = TSLiteral::new_string_literal(SPAN, self.text(text), None, self.ast);
        TSType::new_ts_literal_type(SPAN, literal, self.ast)
    }

    /// `item[]`
    pub(super) fn array(self, item: TSType<'a>) -> TSType<'a> {
        TSType::new_ts_array_type(SPAN, item, self.ast)
    }

    /// `[items]`
    pub(super) fn tuple(self, items: impl IntoIterator<Item = TSType<'a>>) -> TSType<'a> {
        let items = items.into_iter().map(TSTupleElement::from);
        TSType::new_ts_tuple_type(SPAN, ArenaVec::from_iter_in(items, self.ast), self.ast)
    }

    /// `members` joined by `|`, or `never` for none.
    pub(super) fn union(self, members: impl IntoIterator<Item = TSType<'a>>) -> TSType<'a> {
        let mut members = ArenaVec::from_iter_in(members, self.ast);
        match members.len() {
            0 => self.never(),
            1 => members.remove(0),
            _ => TSType::new_ts_union_type(SPAN, members, self.ast),
        }
    }

    /// `{ members }`
    pub(super) fn type_literal(
        self,
        members: impl IntoIterator<Item = TSSignature<'a>>,
    ) -> TSType<'a> {
        TSType::new_ts_type_literal(SPAN, ArenaVec::from_iter_in(members, self.ast), self.ast)
    }

    /// `key?: ty`, with the JSDoc that attaches at `docs`.
    ///
    /// A `key` that isn't an identifier prints quoted.
    pub(super) fn property(
        self,
        docs: Span,
        key: &str,
        optionality: Optionality,
        ty: TSType<'a>,
    ) -> TSSignature<'a> {
        let key = match is_identifier_name_patched(key) {
            true => PropertyKey::new_static_identifier(SPAN, self.text(key), self.ast),
            false => PropertyKey::new_string_literal(SPAN, self.text(key), None, self.ast),
        };
        let optional = optionality == Optionality::Optional;
        let ty = Some(TSTypeAnnotation::boxed(SPAN, ty, self.ast));
        TSSignature::new_ts_property_signature(docs, false, optional, false, key, ty, self.ast)
    }

    /// `[name: key]: ty`
    pub(super) fn index_signature(
        self,
        name: Ident<'a>,
        key: TSType<'a>,
        ty: TSType<'a>,
    ) -> TSSignature<'a> {
        let key = TSTypeAnnotation::boxed(SPAN, key, self.ast);
        let name = TSIndexSignatureName::new(SPAN, name.0, key, self.ast);
        let ty = TSTypeAnnotation::boxed(SPAN, ty, self.ast);
        TSSignature::new_ts_index_signature(SPAN, name, ty, false, false, self.ast)
    }

    /// `typeof name`
    pub(super) fn type_query(self, name: Ident<'a>) -> TSType<'a> {
        let name = TSTypeQueryExprName::new_identifier_reference(SPAN, name.0, self.ast);
        TSType::new_ts_type_query(SPAN, name, None, self.ast)
    }

    /// `typeof import("source").name`
    pub(super) fn typeof_import(self, source: &str, name: Ident<'a>) -> TSType<'a> {
        let source = StringLiteral::new(SPAN, self.text(source), None, self.ast);
        let name = TSImportTypeQualifier::new_identifier(SPAN, name.0, self.ast);
        let import =
            TSTypeQueryExprName::new_ts_import_type(SPAN, source, None, Some(name), None, self.ast);
        TSType::new_ts_type_query(SPAN, import, None, self.ast)
    }

    fn module_export_name(self, name: &str) -> ModuleExportName<'a> {
        let name = self.text(name);
        match is_identifier_name_patched(name) {
            true => ModuleExportName::new_identifier_name(SPAN, name, self.ast),
            false => ModuleExportName::new_string_literal(SPAN, name, None, self.ast),
        }
    }

    fn text(self, text: &str) -> &'a str {
        self.ast.allocator().alloc_str(text)
    }
}

/// Drops the offsets parsed nodes keep from their source.
///
/// Every offset in a program points into its [`Comments`], which oxc reads to place each comment.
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

/// The program's source text, written only to hold its comments.
///
/// Oxc prints each comment from this text, before the node starting at its `attached_to`.
#[derive(Default)]
pub(super) struct Comments {
    source: String,
    comments: Vec<Comment>,
}

impl Comments {
    /// The span of a node led by the doc comment `docs`.
    pub(super) fn jsdoc(&mut self, docs: &[&str]) -> Span {
        let text = text(docs);
        let kind = match &text {
            text if text.is_empty() => return SPAN,
            text if text.contains('\n') => CommentKind::MultiLineBlock,
            _ => CommentKind::SingleLineBlock,
        };
        let start = self.source.len() as u32;
        self.source.push_str(&jsdoc(&text).to_string());
        let end = self.source.len() as u32;
        self.comments.push(Comment {
            span: Span::new(start, end),
            attached_to: end,
            kind,
            position: CommentPosition::Leading,
            newlines: CommentNewlines::Trailing,
            content: CommentContent::Jsdoc,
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

#[cfg(test)]
mod tests {
    use super::Ident;

    #[test]
    fn new_refuses_what_a_module_cant_bind() {
        let names = ["buyNow", "buy-now", "delete", "let", "eval"];
        let bindable = names.into_iter().filter(|&name| Ident::new(name).is_some());
        assert_eq!(Vec::from_iter(bindable), ["buyNow"]);
    }
}
