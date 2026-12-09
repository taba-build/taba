//! TypeScript syntax, one method per form.

use taba::__private::typescript::Optionality;
use taba_rolldown::oxc::{
    allocator::{GetAllocator, Vec as ArenaVec},
    ast::{
        ast::{
            Argument, ArrowFunctionBody, BindingIdentifier, BindingPattern, Declaration,
            Expression, FormalParameter, FormalParameterKind, FormalParameters, FunctionType,
            ImportDeclarationSpecifier, ImportOrExportKind, ModuleExportName, Statement,
            StringLiteral, TSImportTypeQualifier, TSType, TSTypeAnnotation, TSTypeName,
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
/// A name from the app goes through [`new`](Self::new), and taba's own are literals.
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
    pub(super) fn string(self, text: &str) -> Expression<'a> {
        Expression::new_string_literal(SPAN, self.text(text), None, self.ast)
    }

    /// `null`
    pub(super) fn null(self) -> Expression<'a> {
        Expression::new_null_literal(SPAN, self.ast)
    }

    /// `name<arguments>`
    pub(super) fn reference(
        self,
        name: Ident,
        arguments: impl IntoIterator<Item = TSType<'a>>,
    ) -> TSType<'a> {
        let name = TSTypeName::new_identifier_reference(SPAN, name.0, self.ast);
        let arguments = ArenaVec::from_iter_in(arguments, self.ast);
        let arguments = (!arguments.is_empty())
            .then(|| TSTypeParameterInstantiation::boxed(SPAN, arguments, self.ast));
        TSType::new_ts_type_reference(SPAN, name, arguments, self.ast)
    }

    /// `void`
    pub(super) fn void(self) -> TSType<'a> {
        TSType::new_ts_void_keyword(SPAN, self.ast)
    }

    /// `undefined`
    pub(super) fn undefined(self) -> TSType<'a> {
        TSType::new_ts_undefined_keyword(SPAN, self.ast)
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
