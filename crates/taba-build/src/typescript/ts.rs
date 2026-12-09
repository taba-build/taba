//! TypeScript syntax, one method per form.

use taba::__private::typescript::Optionality;
use taba_rolldown::oxc::{
    allocator::{GetAllocator, Vec as ArenaVec},
    ast::{
        ast::{
            Argument, ArrowFunctionBody, BindingIdentifier, BindingPattern, Declaration,
            Expression, FormalParameter, FormalParameterKind, FormalParameters, FunctionType,
            IdentifierName, ImportDeclarationSpecifier, ImportOrExportKind, ModuleExportName,
            PropertyKey, Statement, StringLiteral, TSImportTypeQualifier, TSIndexSignatureName,
            TSLiteral, TSSignature, TSTupleElement, TSType, TSTypeAnnotation, TSTypeName,
            TSTypeParameterInstantiation, TSTypeQueryExprName, VariableDeclarationKind,
            VariableDeclarator,
        },
        builder::AstBuilder,
    },
    span::{SPAN, Span},
    syntax::{identifier::is_identifier_name_patched, keyword::is_reserved_keyword},
};

/// A name JavaScript can bind or read.
///
/// A name taba can refuse goes through [`new`](Self::new), and tsc checks the rest.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Ident(pub(super) &'static str);

impl Ident {
    /// `name`, unless a module can't bind it.
    pub(super) fn new(name: &'static str) -> Option<Self> {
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
    pub(super) fn new(ast: &'a AstBuilder<'a>) -> Self {
        Self { ast }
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
    pub(super) fn specifier(self, imported: Ident, local: Ident) -> ImportDeclarationSpecifier<'a> {
        let imported = ModuleExportName::new_identifier_name(SPAN, imported.0, self.ast);
        let local = BindingIdentifier::new(SPAN, local.0, self.ast);
        let kind = ImportOrExportKind::Value;
        ImportDeclarationSpecifier::new_import_specifier(SPAN, imported, local, kind, self.ast)
    }

    /// `export declaration`, with the JSDoc that attaches at `docs`.
    pub(super) fn export(self, docs: Span, declaration: Declaration<'a>) -> Statement<'a> {
        Statement::new_export_declaration(docs, declaration, self.ast)
    }

    /// `const name = value;`
    pub(super) fn constant(self, name: Ident, value: Expression<'a>) -> Declaration<'a> {
        let name = BindingPattern::new_binding_identifier(SPAN, name.0, self.ast);
        let declarator = VariableDeclarator::new(SPAN, name, None, Some(value), false, self.ast);
        let kind = VariableDeclarationKind::Const;
        Declaration::new_variable_declaration(SPAN, kind, [declarator], false, self.ast)
    }

    /// `declare function name(parameters): returned;`
    pub(super) fn declare_function(
        self,
        name: Ident,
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
        name: Ident,
        optionality: Optionality,
        ty: TSType<'a>,
    ) -> FormalParameter<'a> {
        let name = BindingPattern::new_binding_identifier(SPAN, name.0, self.ast);
        let optional = optionality == Optionality::Optional;
        let ty = Some(TSTypeAnnotation::boxed(SPAN, ty, self.ast));
        FormalParameter::new(SPAN, [], name, ty, None, optional, None, false, false, self.ast)
    }

    /// `(parameters) => body`
    pub(super) fn arrow(
        self,
        parameters: impl IntoIterator<Item = Ident>,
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

    /// `name`
    pub(super) fn name(self, name: Ident) -> Expression<'a> {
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
        name: Ident,
        arguments: impl IntoIterator<Item = TSType<'a>>,
    ) -> TSType<'a> {
        self.qualified(name, [], arguments)
    }

    /// `root.members<arguments>`
    pub(super) fn qualified<'s>(
        self,
        root: Ident,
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
        name: Ident,
        key: TSType<'a>,
        ty: TSType<'a>,
    ) -> TSSignature<'a> {
        let key = TSTypeAnnotation::boxed(SPAN, key, self.ast);
        let name = TSIndexSignatureName::new(SPAN, name.0, key, self.ast);
        let ty = TSTypeAnnotation::boxed(SPAN, ty, self.ast);
        TSSignature::new_ts_index_signature(SPAN, name, ty, false, false, self.ast)
    }

    /// `typeof import("source").name`
    pub(super) fn typeof_import(self, source: &str, name: Ident) -> TSType<'a> {
        let source = StringLiteral::new(SPAN, self.text(source), None, self.ast);
        let name = TSImportTypeQualifier::new_identifier(SPAN, name.0, self.ast);
        let import =
            TSTypeQueryExprName::new_ts_import_type(SPAN, source, None, Some(name), None, self.ast);
        TSType::new_ts_type_query(SPAN, import, None, self.ast)
    }

    fn text(self, text: &str) -> &'a str {
        self.ast.allocator().alloc_str(text)
    }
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
