//! Taba's derives.
//!
//! [`Output`](macro@Output) describes what `#[derive(Serialize)]` writes as a TypeScript type,
//! and [`Input`](macro@Input) what `#[derive(Deserialize)]` reads. Both read serde's `#[serde(...)]`
//! attributes with serde's own parser, `serde_derive_internals`.
//!
//! # Attributes
//!
//! Every serde [container], [variant] and [field] attribute works as serde documents it, except
//! these, which fail to compile.
//!
//! Not supported yet:
//!
//! * `untagged` on a variant of a tagged enum
//! * `variant_identifier` and `field_identifier` on a type
//! * `with`, `serialize_with` and `deserialize_with` on a variant
//! * `skip_serializing_if` on a tuple field
//!
//! Never supported:
//!
//! * `skip` on a newtype's field (a newtype is its one value)
//! * `flatten` with `deny_unknown_fields` (serde's docs rule out the pair)
//! * a const parameter the JSON uses (TypeScript has none)
//!
//! `#[taba(with = "Type")]` describes a field or type as `Type`, for both directions. Its
//! `serialize_with` and `deserialize_with` keys do the same for [`Output`](macro@Output) or
//! [`Input`](macro@Input) alone. Serde has to treat the field or type like `Type`, inside an
//! internally tagged enum too.
//!
//! Use it on a field that has serde's `serialize_with`, `deserialize_with` or a `with` module, or
//! whose type is from another crate. Use it on a type whose serde impls you wrote by hand.
//!
//! JavaScript rounds an integer past 2<sup>53</sup>, so a 64-bit integer fails to compile without
//! `#[taba(allow_precision_loss)]`. It covers the field or type it's on, but not another derived
//! type:
//!
//! ```rust,ignore
//! #[derive(Serialize, Output)]
//! #[taba(allow_precision_loss)]
//! struct TodoStats {
//!     created: u64,     // number
//!     by_day: Vec<u64>, // number[]
//!     oldest: Todo,     // Todo needs its own
//! }
//! ```
//!
//! Values like `u64::MAX` round out of range and fail to read back.
//!
//! A procedure's `Output` or `Error` that's a bare 64-bit integer needs a newtype, like
//! `#[taba(allow_precision_loss)] struct TodoCount(u64);`.
//!
//! # Type parameters
//!
//! A generic type is declared once in TypeScript, like `Page<T>`. Its field types can ask only
//! taba's traits and std's derivable ones of a type parameter, and one that needs more fails to
//! compile, even when the type declares the bound:
//!
//! ```rust,ignore
//! trait Freight {}
//!
//! #[derive(Serialize, Output)]
//! struct Shipment<T: Freight> {
//!     cargo: T,
//! }
//!
//! // the trait bound `T: Freight` is not satisfied
//! #[derive(Serialize, Output)]
//! struct Load<T: Freight> {
//!     shipments: Vec<Shipment<T>>,
//! }
//! ```
//!
//! Add a bound only where it's needed. Here that's `Shipment`'s impls rather than its definition,
//! as the [API guidelines] recommend, and then `Load` needs no bound and both derive. A field of
//! another crate's type takes `#[taba(with = "...")]` instead.
//!
//! [API guidelines]: https://rust-lang.github.io/api-guidelines/future-proofing.html#c-struct-bounds
//! [container]: https://serde.rs/container-attrs.html
//! [variant]: https://serde.rs/variant-attrs.html
//! [field]: https://serde.rs/field-attrs.html
#![cfg_attr(docsrs, feature(doc_cfg))]

use std::{env, fs, mem, ptr};

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as Tokens};
use quote::{ToTokens, quote, quote_spanned};
use serde_derive_internals::{
    Ctxt, Derive,
    ast::{Container, Data, Field, Style, Variant},
    attr::{self, Identifier, RenameRule, TagType},
    name::MultiName,
    replace_receiver,
};
use syn::{
    Attribute, DeriveInput, Generics, Ident, LitStr,
    ext::IdentExt,
    parse_macro_input, parse_quote,
    spanned::Spanned,
    visit::{self, Visit},
    visit_mut::{self, VisitMut},
};

/// Describes what `#[derive(Serialize)]` writes, from the same [attributes](crate#attributes).
#[proc_macro_derive(Output, attributes(serde, taba))]
pub fn output(input: TokenStream) -> TokenStream {
    let expanded = derive(Direction::Output, parse_macro_input!(input));
    expanded.unwrap_or_else(syn::Error::into_compile_error).into()
}

/// Describes what `#[derive(Deserialize)]` reads, from the same [attributes](crate#attributes).
#[proc_macro_derive(Input, attributes(serde, taba))]
pub fn input(input: TokenStream) -> TokenStream {
    let expanded = derive(Direction::Input, parse_macro_input!(input));
    expanded.unwrap_or_else(syn::Error::into_compile_error).into()
}

#[derive(Copy, Clone)]
enum Direction {
    Output,
    Input,
}

impl From<Direction> for Derive {
    fn from(value: Direction) -> Self {
        match value {
            Direction::Output => Self::Serialize,
            Direction::Input => Self::Deserialize,
        }
    }
}

impl ToTokens for Direction {
    fn to_tokens(&self, tokens: &mut Tokens) {
        tokens.extend(match self {
            Direction::Output => quote!(_taba::Direction::Output),
            Direction::Input => quote!(_taba::Direction::Input),
        });
    }
}

impl Direction {
    fn shape(self, json: Json) -> Tokens {
        json.apply_attrs(self.item(json, quote!(__SHAPE), quote!(_taba::Shape)))
    }

    fn tagged(self, json: Json) -> Tokens {
        json.apply_attrs(self.item(json, quote!(__TAGGED), quote!(_taba::Shape)))
    }

    fn optionality(self, json: Json) -> Option<Tokens> {
        match self {
            Direction::Output => None,
            Direction::Input => {
                Some(self.item(json, quote!(__OPTIONALITY), quote!(_taba::Optionality)))
            }
        }
    }

    fn item(self, json: Json, item: Tokens, ty: Tokens) -> Tokens {
        let path = self.trait_path();
        let described = json.ty;
        match json.remote {
            None => quote!(<#described as #path>::#item),
            Some(remote) => quote! {{
                const fn of<T: #path>(_: ::core::marker::PhantomData<T>) -> #ty {
                    <T as #path>::#item
                }

                of(#remote(::core::marker::PhantomData::<#described>))
            }},
        }
    }

    fn trait_path(self) -> Tokens {
        match self {
            Direction::Output => quote!(_taba::Output),
            Direction::Input => quote!(_taba::Input),
        }
    }

    fn with_key(self) -> &'static str {
        match self {
            Direction::Output => "serialize_with",
            Direction::Input => "deserialize_with",
        }
    }

    fn serde_fn(self) -> &'static str {
        match self {
            Direction::Output => "serialize",
            Direction::Input => "deserialize",
        }
    }

    /// The function a `remote` type adds beside serde's, returning the type.
    fn taba_fn(self) -> &'static str {
        match self {
            Direction::Output => "__taba_output",
            Direction::Input => "__taba_input",
        }
    }

    fn name(self, name: &MultiName) -> String {
        match self {
            Direction::Output => name.serialize_name().value.clone(),
            Direction::Input => name.deserialize_name().value.clone(),
        }
    }

    fn converted(self, container: &attr::Container) -> Option<&syn::Type> {
        match self {
            Direction::Output => container.type_into(),
            Direction::Input => container.type_from().or(container.type_try_from()),
        }
    }

    fn skips(self, field: &attr::Field) -> bool {
        match self {
            Direction::Output => field.skip_serializing(),
            Direction::Input => field.skip_deserializing(),
        }
    }

    fn skips_variant(self, variant: &attr::Variant) -> bool {
        match self {
            Direction::Output => variant.skip_serializing(),
            Direction::Input => variant.skip_deserializing(),
        }
    }

    /// Whether `skip_serializing_if` may leave the field out.
    fn skips_if(self, field: &attr::Field) -> bool {
        match self {
            Direction::Output => field.skip_serializing_if().is_some(),
            Direction::Input => false,
        }
    }

    /// Whether serde's `default` fills in the field when its key is missing.
    fn defaults(self, container: &attr::Container, field: &attr::Field) -> bool {
        match self {
            Direction::Output => false,
            Direction::Input => !field.default().is_none() || !container.default().is_none(),
        }
    }

    /// Whether serde promises to reject keys the type doesn't declare.
    fn rejects(self, container: &attr::Container) -> bool {
        match self {
            Direction::Output => false,
            Direction::Input => container.deny_unknown_fields(),
        }
    }

    /// The `tag` key serde leads a named struct's object with, when writing.
    fn struct_tag(self, container: &attr::Container) -> Option<&str> {
        let TagType::Internal { tag } = container.tag() else { return None };
        match self {
            Direction::Output => Some(tag),
            Direction::Input => None,
        }
    }

    fn serde_with(self, field: &attr::Field) -> Option<&syn::ExprPath> {
        match self {
            Direction::Output => field.serialize_with(),
            Direction::Input => field.deserialize_with(),
        }
    }

    fn hides(self, field: &attr::Field) -> bool {
        self.serde_with(field).is_some()
    }

    fn hides_variant(self, variant: &attr::Variant) -> bool {
        match self {
            Direction::Output => variant.serialize_with().is_some(),
            Direction::Input => variant.deserialize_with().is_some(),
        }
    }
}

/// Reports every mistake before writing any code, like serde's derives.
fn derive(direction: Direction, mut input: DeriveInput) -> syn::Result<Tokens> {
    // serde's parser requires its private module (serde_derive_internals)
    let private = syn::Ident::new("__private", Span::call_site());
    replace_receiver(&mut input);
    let mut itself = Itself { ident: input.ident.clone(), swapped: None };
    itself.visit_data_mut(&mut input.data);

    let ctxt = Ctxt::new();
    let container = Container::from_ast(&ctxt, &input, Derive::from(direction), &private);
    let Some(container) = container else {
        // serde's parser reports an error whenever it returns none
        return Err(ctxt.check().unwrap_err());
    };
    let taba = Taba::from_ast(&ctxt, direction, &container);
    let expander = Expander::new(&ctxt, direction, &container, &taba);
    ctxt.check()?;

    Ok(expander.expand(itself.swapped))
}

struct Taba<'a> {
    container: Attrs,
    fields: Vec<FieldAttrs<'a>>,
}

struct FieldAttrs<'a> {
    original: &'a syn::Field,
    taba: Attrs,

    /// Its `remote` type's function, from `#[serde(with = ...)]`.
    remote: Option<syn::Path>,
}

impl<'a> Taba<'a> {
    fn from_ast(ctxt: &Ctxt, direction: Direction, container: &Container<'a>) -> Self {
        let fields: Vec<&Field> = match &container.data {
            Data::Struct(_, fields) => fields.iter().collect(),
            Data::Enum(variants) => {
                for variant in variants {
                    if variant.original.attrs.iter().any(|attr| attr.path().is_ident("taba")) {
                        let message = "`#[taba(...)]` on a variant isn't supported";
                        ctxt.error_spanned_by(variant.original, message);
                    }
                }
                variants.iter().flat_map(|variant| &variant.fields).collect()
            }
        };

        let fields = fields.into_iter().map(|field| FieldAttrs {
            original: field.original,
            taba: Attrs::parse(ctxt, direction, &field.original.attrs),
            remote: with(direction, &field.attrs),
        });
        Self {
            container: Attrs::parse(ctxt, direction, &container.original.attrs),
            fields: fields.collect(),
        }
    }

    fn attrs(&self, field: &Field) -> Option<&FieldAttrs<'a>> {
        self.fields.iter().find(|attrs| ptr::eq(attrs.original, field.original))
    }

    fn field(&self, field: &Field) -> Option<&syn::Type> {
        self.attrs(field)?.taba.stand_in.as_ref()
    }

    fn allows_precision_loss(&self, field: &Field) -> bool {
        self.container.allows_precision_loss
            || self.attrs(field).is_some_and(|attrs| attrs.taba.allows_precision_loss)
    }

    fn with(&self, field: &Field) -> Option<&syn::Path> {
        self.attrs(field)?.remote.as_ref()
    }

    fn json(&'a self, field: &Field<'a>) -> Json<'a> {
        let allows_precision_loss = self.allows_precision_loss(field);
        match self.field(field) {
            Some(ty) => Json { ty, remote: None, allows_precision_loss },
            None => Json { ty: field.ty, remote: self.with(field), allows_precision_loss },
        }
    }
}

/// What `#[taba(...)]` says on a type or field.
#[derive(Default)]
struct Attrs {
    stand_in: Option<syn::Type>,
    allows_precision_loss: bool,
}

impl Attrs {
    fn parse(ctxt: &Ctxt, direction: Direction, attrs: &[Attribute]) -> Self {
        let mut parsed = Self::default();
        for attr in attrs.iter().filter(|attr| attr.path().is_ident("taba")) {
            let result = attr.parse_nested_meta(|meta| {
                let key = meta.path.require_ident()?.to_string();
                let duplicate = match key.as_str() {
                    "allow_precision_loss" => mem::replace(&mut parsed.allows_precision_loss, true),
                    "with" | "serialize_with" | "deserialize_with" => {
                        let ty: syn::Type = meta.value()?.parse::<LitStr>()?.parse()?;
                        let applies = key == "with" || key == direction.with_key();
                        applies && parsed.stand_in.replace(ty).is_some()
                    }
                    _ => return Err(meta.error("unknown `taba` attribute")),
                };

                if duplicate {
                    return Err(meta.error(format!("duplicate `taba` attribute `{key}`")));
                }

                Ok(())
            });

            if let Err(error) = result {
                ctxt.syn_error(error);
            }
        }

        parsed
    }
}

/// The `remote` type's function beside the one serde calls, like `Def::__taba_output`.
///
/// serde reads `with = "Def"` as `Def::serialize`.
fn with(direction: Direction, field: &attr::Field) -> Option<syn::Path> {
    let mut path = direction.serde_with(field)?.path.clone();
    let last = path.segments.last_mut()?;
    if last.ident != direction.serde_fn() {
        return None;
    }

    last.ident = Ident::new(direction.taba_fn(), last.ident.span());
    Some(path)
}

/// The JSON representation of a type.
#[derive(Copy, Clone)]
struct Json<'a> {
    /// The type, or the one `#[taba(with = ...)]` describes it as.
    ty: &'a syn::Type,

    /// The path to a `remote` type, from `#[serde(with = ...)]`.
    remote: Option<&'a syn::Path>,

    /// Whether 64-bit integers can be a `number`, which loses precision past 2<sup>53</sup>.
    allows_precision_loss: bool,
}

impl Json<'_> {
    fn apply_attrs(self, shape: Tokens) -> Tokens {
        match self.allows_precision_loss {
            true => quote!(_taba::Shape::Marked(_taba::Mark::AllowPrecisionLoss, &#shape)),
            false => shape,
        }
    }
}

fn present<'a>(direction: Direction, data: &'a Data<'a>) -> Vec<&'a Field<'a>> {
    let fields: Vec<&[Field]> = match data {
        Data::Struct(_, fields) => vec![fields],
        Data::Enum(variants) => variants
            .iter()
            .filter(|variant| !direction.skips_variant(&variant.attrs))
            .map(|variant| &*variant.fields)
            .collect(),
    };
    let fields = fields.into_iter().flatten();
    fields.filter(|field| !direction.skips(&field.attrs)).collect()
}

struct Expander<'a> {
    direction: Direction,
    container: &'a Container<'a>,
    taba: &'a Taba<'a>,
    source: Source<'a>,

    /// The type parameters its TypeScript declaration takes, in order.
    parameters: Vec<Ident>,
}

/// Where a type's JSON comes from.
enum Source<'a> {
    /// Another type's JSON.
    Through(Json<'a>),

    /// Its own fields or variants.
    Own(&'a Data<'a>),
}

impl<'a> Source<'a> {
    fn jsons(&self, direction: Direction, taba: &'a Taba<'a>) -> Vec<Json<'a>> {
        match self {
            Source::Through(json) => vec![*json],
            Source::Own(data) => {
                present(direction, data).into_iter().map(|field| taba.json(field)).collect()
            }
        }
    }
}

impl<'a> Expander<'a> {
    fn new(
        ctxt: &Ctxt,
        direction: Direction,
        container: &'a Container<'a>,
        taba: &'a Taba<'a>,
    ) -> Self {
        let transparent = container.data.all_fields().find(|field| field.attrs.transparent());
        let through = taba.container.stand_in.as_ref().or(direction.converted(&container.attrs));
        let through = through.map(|ty| {
            let allows_precision_loss = taba.container.allows_precision_loss;
            Json { ty, remote: None, allows_precision_loss }
        });
        let (source, fields): (_, Vec<_>) = match (through, transparent) {
            (Some(json), _) => (Source::Through(json), Vec::new()),
            (None, Some(field)) => (Source::Through(taba.json(field)), vec![field]),
            (None, None) => (Source::Own(&container.data), present(direction, &container.data)),
        };

        // the bare identifiers in the types the shape is built from
        let mut mentions = Mentions(Vec::new());
        for json in source.jsons(direction, taba) {
            mentions.visit_type(json.ty);
        }

        let generics = container.generics;
        for param in generics.const_params().filter(|param| mentions.0.contains(&param.ident)) {
            let message = "a const parameter in the JSON isn't supported: TypeScript has none";
            ctxt.error_spanned_by(param, message);
        }
        let used = generics.type_params().filter(|param| mentions.0.contains(&param.ident));
        let parameters = used.map(|param| param.ident.clone()).collect();

        for field in fields {
            if direction.hides(&field.attrs)
                && taba.field(field).is_none()
                && taba.with(field).is_none()
            {
                let key = direction.with_key();
                let message = format!(
                    "serde's `{key}` hides this field's JSON: name a type with the same JSON \
                     under the matching key, like `#[taba(with = \"String\")]`"
                );
                ctxt.error_spanned_by(field.original, message);
            }
        }

        let expander = Self { direction, container, taba, source, parameters };
        expander.refuse(ctxt);
        expander
    }

    /// Refuses a type the derive can't describe.
    fn refuse(&self, ctxt: &Ctxt) {
        let container = self.container;
        let original = container.original;
        if !matches!(container.attrs.identifier(), Identifier::No) {
            ctxt.error_spanned_by(original, "identifier enums aren't supported yet");
        }
        let tagged = !matches!(container.attrs.tag(), TagType::None);
        if tagged && let Data::Enum(variants) = &container.data {
            for variant in variants.iter().filter(|variant| variant.attrs.untagged()) {
                let message = "`untagged` on a variant of a tagged enum isn't supported yet";
                ctxt.error_spanned_by(variant.original, message);
            }
        }

        let Source::Own(data) = self.source else { return };
        match data {
            Data::Enum(variants) => {
                for variant in variants {
                    if self.direction.hides_variant(&variant.attrs) {
                        let message = "`with` on a variant isn't supported";
                        ctxt.error_spanned_by(variant.original, message);
                    }
                    if !self.direction.skips_variant(&variant.attrs) {
                        self.refuse_fields(ctxt, variant.style, &variant.fields);
                    }
                }
            }
            Data::Struct(style, fields) => self.refuse_fields(ctxt, *style, fields),
        }
    }

    fn refuse_fields(&self, ctxt: &Ctxt, style: Style, fields: &[Field]) {
        if matches!(style, Style::Newtype) && self.direction.skips(&fields[0].attrs) {
            // a newtype has only one field
            let message = "`skip` on a newtype's field isn't supported";
            ctxt.error_spanned_by(fields[0].original, message);
        }

        for field in self.present(fields) {
            if matches!(style, Style::Tuple) && self.direction.skips_if(&field.attrs) {
                // skipping a tuple element shifts later positions
                let message = "`skip_serializing_if` on a tuple field isn't supported";
                ctxt.error_spanned_by(field.original, message);
            }
            if field.attrs.flatten() && self.direction.rejects(&self.container.attrs) {
                let message = "`flatten` with `deny_unknown_fields` isn't supported";
                ctxt.error_spanned_by(field.original, message);
            }
        }
    }

    /// The derive's output.
    ///
    /// `itself` is the name the type's references to itself were swapped for, if it has any.
    fn expand(&self, itself: Option<Ident>) -> Tokens {
        let named = named(self.container.generics, &self.parameters);
        let reference = self.reference(&named);
        let named_fn = self.named_fn();
        let itself = itself.map(|itself| self.itself(&itself, &reference));
        let trait_impl = self.trait_impl(&reference);
        let request = self.request(&named);
        let remote = self.remote();
        let jsons = self.source.jsons(self.direction, self.taba);
        let integer_checks = jsons.into_iter().map(|json| self.integer_check(json));
        quote! {
            const _: () = {
                use ::taba::__private::typescript as _taba;

                #named_fn
                #itself
                #trait_impl
                #request
                #remote
                #(#integer_checks)*
            };
        }
    }

    /// The block-local `named`, which returns the type's `Named`.
    fn named_fn(&self) -> Tokens {
        let container = self.container;
        let generics = container.generics;
        let lifetimes: Vec<_> = generics.lifetimes().map(|param| &param.lifetime).collect();
        let type_params: Vec<_> = generics.type_params().map(|param| &param.ident).collect();
        let consts = generics.const_params().map(|param| &param.ident);
        let const_types = generics.const_params().map(|param| &param.ty);
        let parameters = &self.parameters;
        let name = container.ident.unraw().to_string();
        let names = parameters.iter().map(|parameter| parameter.unraw().to_string());
        let docs = docs(&container.original.attrs);
        let direction = self.direction;
        let shape = self.shape();
        let location = location(container.ident.span());
        quote! {
            fn named<#(#lifetimes,)* #(#type_params,)* #(const #consts: #const_types),*>()
            -> &'static _taba::Named
            where
                #(#lifetimes: 'static,)*
                #(#type_params: 'static,)*
                #(#parameters: _taba::Placeholder,)*
            {
                &const {
                    _taba::Named {
                        module_path: ::core::module_path!(),
                        name: #name,
                        parameters: &[#(#names),*],
                        docs: #docs,
                        direction: #direction,
                        location: #location,
                        shape: #shape,
                    }
                }
            }
        }
    }

    /// `__Itself`, which stands in for the type in its own fields.
    fn itself(&self, itself: &Ident, reference: &Tokens) -> Tokens {
        let path = self.direction.trait_path();
        let parameters = &self.parameters;
        let mut generics = self.container.generics.clone();
        for param in generics.type_params_mut() {
            param.bounds = parse_quote!(?Sized);
        }
        let lifetimes = generics.lifetimes().map(|param| &param.lifetime);
        let type_params = generics.type_params().map(|param| &param.ident);
        let (params, ty_generics, _) = generics.split_for_impl();
        quote! {
            struct #itself #params(
                ::core::marker::PhantomData<(#(&#lifetimes (),)* #(*const #type_params,)*)>,
            );

            impl #params #path for #itself #ty_generics
            where
                #(#parameters: #path,)*
            {
                const __SHAPE: _taba::Shape = #reference;
            }
        }
    }

    /// The `Input` or `Output` impl.
    fn trait_impl(&self, reference: &Tokens) -> Tokens {
        let ident = &self.container.ident;
        let path = self.direction.trait_path();
        let parameters = &self.parameters;
        let (impl_generics, ty_generics, where_clause) = self.container.generics.split_for_impl();
        let predicates = where_clause.map(|clause| &clause.predicates);
        let inner = self.inner();
        let inner_bound = self.inner_bound(inner);
        let optionality = self.optionality();
        let tagged = self.tagged(inner);
        quote! {
            impl #impl_generics #path for #ident #ty_generics
            where
                #(#parameters: #path,)*
                #inner_bound
                #predicates
            {
                const __SHAPE: _taba::Shape = #reference;
                #optionality
                #tagged
            }
        }
    }

    /// The `Request` impl and its procedure's checks, for a type that isn't generic.
    fn request(&self, named: &Tokens) -> Option<Tokens> {
        let Direction::Input = self.direction else { return None };
        if !self.container.generics.params.is_empty() {
            return None;
        }

        let ident = &self.container.ident;
        let name = RenameRule::CamelCase.apply_to_variant(&ident.unraw().to_string());
        let procedure = quote!(::taba::__private::procedure);
        let checks = quote_spanned! {ident.span()=>
            // unused when the type is a procedure
            #[allow(unused_imports)]
            use #procedure::NotProcedure as _;

            const _: () = <_taba::HoldsBigInt<{ #procedure::BigInts::<#ident>::OUTPUT }>
                as #procedure::LosslessOutput>::CHECKED;
            const _: () = <_taba::HoldsBigInt<{ #procedure::BigInts::<#ident>::ERROR }>
                as #procedure::LosslessError>::CHECKED;
        };

        Some(quote! {
            #[diagnostic::do_not_recommend]
            impl _taba::Request for #ident {
                const __NAME: &'static str = #name;

                fn named() -> &'static _taba::Named {
                    #named()
                }
            }

            #checks
        })
    }

    /// A `remote` type's function beside serde's.
    fn remote(&self) -> Option<Tokens> {
        let remote = self.container.attrs.remote()?;
        let ident = &self.container.ident;
        let vis = &self.container.original.vis;
        let taba_fn = Ident::new(self.direction.taba_fn(), Span::call_site());
        let (impl_generics, ty_generics, where_clause) = self.container.generics.split_for_impl();
        Some(quote! {
            impl #impl_generics #ident #ty_generics #where_clause {
                #[doc(hidden)]
                #vis const fn #taba_fn(
                    _: ::core::marker::PhantomData<#remote #ty_generics>,
                ) -> ::core::marker::PhantomData<Self> {
                    ::core::marker::PhantomData
                }
            }
        })
    }

    /// A const that fails to compile if `json` holds a 64-bit integer.
    fn integer_check(&self, json: Json) -> Tokens {
        let mut replace =
            ReplaceGenerics { generics: self.container.generics, parameters: &self.parameters };
        let mut ty = json.ty.clone();
        replace.visit_type_mut(&mut ty);
        let mut remote = json.remote.cloned();
        if let Some(remote) = &mut remote {
            replace.visit_path_mut(remote);
        }
        let shape = self.direction.shape(Json { ty: &ty, remote: remote.as_ref(), ..json });

        // the last token's span on `>` makes the error underline the whole type
        let first = json.ty.span();
        let tokens = json.ty.to_token_stream().into_iter();
        let close = quote_spanned!(tokens.last().map_or(first, |token| token.span())=> >);
        let holds = quote_spanned! {first=>
            _taba::HoldsBigInt<{ _taba::Shape::holds_bigint(&#shape) }#close
        };
        quote_spanned!(first=> const _: () = <#holds as _taba::Lossless>::CHECKED;)
    }

    /// A reference to the type, with each parameter it uses as an argument.
    fn reference(&self, named: &Tokens) -> Tokens {
        let arguments = self.parameters.iter().map(|parameter| {
            let ty = parse_quote!(#parameter);
            self.direction.shape(Json { ty: &ty, remote: None, allows_precision_loss: false })
        });
        quote!(_taba::Shape::Reference(#named, &[#(#arguments),*]))
    }

    /// The bound the items taken from `inner` need at the real parameters.
    ///
    /// `BTreeMap<T, u32>: Input` also needs `T: Key`.
    fn inner_bound(&self, inner: Option<Json>) -> Option<Tokens> {
        let Json { ty: inner, remote: None, .. } = inner? else { return None };
        let path = self.direction.trait_path();
        // without parameters the bound adds nothing, and rustc would report a missing impl twice
        (!self.parameters.is_empty()).then(|| quote!(#inner: #path,))
    }

    fn shape(&self) -> Tokens {
        match self.source {
            Source::Through(json) => self.direction.shape(json),
            Source::Own(Data::Enum(variants)) => self.variants(variants),
            Source::Own(Data::Struct(Style::Struct, fields)) => {
                object(self.struct_object(self.struct_tag(), fields))
            }
            Source::Own(Data::Struct(style, fields)) => self.fields(*style, fields),
        }
    }

    /// The type's `__OPTIONALITY` item, if it has one.
    fn optionality(&self) -> Option<Tokens> {
        let Source::Through(json) = self.source else { return None };
        let optionality = self.direction.optionality(json)?;
        Some(quote!(const __OPTIONALITY: _taba::Optionality = #optionality;))
    }

    /// The type serde hands the value to, whose impl this one takes items from.
    ///
    /// A newtype struct passes on only `__TAGGED`. serde reports its missing field even when it
    /// holds an `Option`.
    fn inner(&self) -> Option<Json<'a>> {
        match self.source {
            Source::Through(json) => Some(json),
            Source::Own(Data::Struct(Style::Newtype, fields)) => Some(self.taba.json(&fields[0])),
            Source::Own(_) => None,
        }
    }

    /// The type's `__TAGGED` item, taken from `inner`.
    fn tagged(&self, inner: Option<Json>) -> Option<Tokens> {
        let tagged = self.direction.tagged(inner?);
        Some(quote!(const __TAGGED: _taba::Shape = #tagged;))
    }

    fn struct_tag(&self) -> Option<Tokens> {
        let tag = self.direction.struct_tag(&self.container.attrs)?;
        let name = self.direction.name(self.container.attrs.name());
        Some(required(tag, self.container.ident.span(), literal(&name)))
    }

    /// An object of `fields`, led by `tag` when there is one.
    fn struct_object(&self, tag: Option<Tokens>, fields: &[Field]) -> Tokens {
        let (flattened, keyed): (Vec<_>, Vec<_>) =
            self.present(fields).partition(|field| field.attrs.flatten());
        let properties = tag.into_iter().chain(keyed.iter().map(|field| self.property(field)));
        if flattened.is_empty() {
            return keys(properties, self.rest());
        }
        let shapes = flattened.iter().map(|field| self.flattened(field));
        keys(properties, quote!(_taba::Rest::Flattened(&[#(#shapes),*])))
    }

    /// The `Rest` of an object no field flattens into.
    fn rest(&self) -> Tokens {
        match self.direction.rejects(&self.container.attrs) {
            true => quote!(_taba::Rest::Rejected),
            false => quote!(_taba::Rest::Ignored),
        }
    }

    /// The keys a flattened field adds, none when `skip_serializing_if` skips it.
    fn flattened(&self, field: &Field) -> Tokens {
        let shape = self.direction.shape(self.taba.json(field));
        if self.direction.skips_if(&field.attrs) {
            return union([shape, quote!(_taba::Shape::Null)]);
        }
        shape
    }

    /// The fields serde writes or reads, in order.
    fn present<'f>(&self, fields: &'f [Field<'f>]) -> impl Iterator<Item = &'f Field<'f>> {
        fields.iter().filter(|field| !self.direction.skips(&field.attrs))
    }

    fn fields(&self, style: Style, fields: &[Field]) -> Tokens {
        match style {
            Style::Struct => object(self.struct_object(None, fields)),
            Style::Tuple => self.tuple(fields),
            Style::Newtype => self.direction.shape(self.taba.json(&fields[0])),
            Style::Unit => quote!(_taba::Shape::Null),
        }
    }

    fn tuple(&self, fields: &[Field]) -> Tokens {
        let elements =
            self.present(fields).map(|field| self.direction.shape(self.taba.json(field)));
        quote!(_taba::Shape::Tuple(&[#(#elements),*]))
    }

    fn property(&self, field: &Field) -> Tokens {
        let key = self.direction.name(field.attrs.name());
        let optionality = self.key_optionality(field);
        let docs = docs(&field.original.attrs);
        let location = location(field.member.span());
        let shape = self.direction.shape(self.taba.json(field));
        quote! {
            _taba::Property {
                key: #key,
                location: #location,
                optionality: #optionality,
                docs: #docs,
                shape: #shape,
            }
        }
    }

    /// Whether serde lets the field's key be missing.
    fn key_optionality(&self, field: &Field) -> Tokens {
        let skipped = self.direction.skips_if(&field.attrs);
        let defaulted = self.direction.defaults(&self.container.attrs, &field.attrs);
        if skipped || defaulted {
            return quote!(_taba::Optionality::Optional);
        }
        // serde requires the key under `with` or `deserialize_with`, even for an `Option`
        if self.direction.hides(&field.attrs) {
            return quote!(_taba::Optionality::Required);
        }
        let optionality = self.direction.optionality(self.taba.json(field));
        optionality.unwrap_or_else(|| quote!(_taba::Optionality::Required))
    }

    fn variants(&self, variants: &[Variant]) -> Tokens {
        let present =
            variants.iter().filter(|variant| !self.direction.skips_variant(&variant.attrs));
        match self.container.attrs.tag() {
            TagType::None => untagged(present.map(|variant| self.untagged(variant))),
            TagType::External => union(present.map(|variant| self.externally_tagged(variant))),
            TagType::Internal { tag } => {
                tagged(tag, present.map(|variant| self.internally_tagged(variant)))
            }
            TagType::Adjacent { tag, content } => {
                tagged(tag, present.map(|variant| self.adjacently_tagged(content, variant)))
            }
        }
    }

    /// The variant's JSON without a tag.
    fn untagged(&self, variant: &Variant) -> Tokens {
        self.fields(variant.style, &variant.fields)
    }

    fn externally_tagged(&self, variant: &Variant) -> Tokens {
        let name = self.direction.name(variant.attrs.name());
        if matches!(variant.style, Style::Unit) {
            return literal(&name);
        }
        let value = required(&name, variant.ident.span(), self.untagged(variant));
        object(keys([value], self.rest()))
    }

    fn internally_tagged(&self, variant: &Variant) -> Tokens {
        let object = match variant.style {
            // serde takes extra keys here, with `deny_unknown_fields` or without
            Style::Unit => keys([], quote!(_taba::Rest::Ignored)),
            Style::Struct => self.struct_object(None, &variant.fields),
            Style::Newtype => {
                let inner = self.direction.tagged(self.taba.json(&variant.fields[0]));
                keys([], quote!(_taba::Rest::Flattened(&[#inner])))
            }
            Style::Tuple => {
                unreachable!("serde_derive_internals refuses tuple variants under internal tagging")
            }
        };

        self.variant(variant, object)
    }

    fn adjacently_tagged(&self, content: &str, variant: &Variant) -> Tokens {
        let value = match variant.style {
            Style::Unit => None,
            _ => Some(required(content, variant.ident.span(), self.untagged(variant))),
        };

        self.variant(variant, keys(value, self.rest()))
    }

    fn variant(&self, variant: &Variant, object: Tokens) -> Tokens {
        let name = self.direction.name(variant.attrs.name());
        let location = location(variant.ident.span());
        quote!(_taba::Variant { name: #name, location: #location, object: #object })
    }
}

/// Swaps each field type naming the type itself, like `Tree<T>`, for `__Itself<T>`.
struct Itself {
    ident: Ident,
    swapped: Option<Ident>,
}

impl VisitMut for Itself {
    fn visit_path_mut(&mut self, path: &mut syn::Path) {
        if path.leading_colon.is_none()
            && path.segments.len() == 1
            && let Some(segment) = path.segments.first_mut()
            && segment.ident == self.ident
        {
            let swapped = &mut self.swapped;
            let itself = swapped.get_or_insert_with(|| Ident::new("__Itself", Span::call_site()));
            segment.ident = itself.clone();
        }
        visit_mut::visit_path_mut(self, path);
    }
}

/// The bare identifiers some types mention.
struct Mentions(Vec<Ident>);

impl<'ast> Visit<'ast> for Mentions {
    fn visit_path(&mut self, path: &'ast syn::Path) {
        // serde's bounds skip it too, since `PhantomData<T>` is `null` whatever `T` is
        if path.segments.last().is_some_and(|segment| segment.ident == "PhantomData") {
            return;
        }
        if let Some(ident) = path.get_ident() {
            self.0.push(ident.clone());
        }
        visit::visit_path(self, path);
    }
}

/// Replaces the generics in a field's type, which its check can't name.
///
/// ```rust,ignore
/// struct Page<'a, T, const N: usize> {
///     items: Vec<T>,              // Vec<Parameter<0>>
///     name: &'a str,              // &'static str
///     size: PhantomData<[u8; N]>, // PhantomData<()>
/// }
/// ```
struct ReplaceGenerics<'a> {
    generics: &'a Generics,
    parameters: &'a [Ident],
}

impl VisitMut for ReplaceGenerics<'_> {
    fn visit_lifetime_mut(&mut self, lifetime: &mut syn::Lifetime) {
        if self.generics.lifetimes().any(|param| param.lifetime == *lifetime) {
            *lifetime = syn::Lifetime::new("'static", lifetime.span());
        }
    }

    fn visit_path_mut(&mut self, path: &mut syn::Path) {
        // its JSON is `null` whatever it holds, even a const parameter
        if let Some(segment) = path.segments.last_mut()
            && segment.ident == "PhantomData"
        {
            segment.arguments = syn::PathArguments::AngleBracketed(parse_quote!(<()>));
            return;
        }
        visit_mut::visit_path_mut(self, path);
    }

    fn visit_type_mut(&mut self, ty: &mut syn::Type) {
        if let syn::Type::Path(path) = ty
            && path.qself.is_none()
            && let Some(ident) = path.path.get_ident()
            && self.generics.type_params().any(|param| param.ident == *ident)
        {
            *ty = placeholder(ident, self.parameters);
            return;
        }
        visit_mut::visit_type_mut(self, ty);
    }
}

/// The generated `named`, with an argument for each generic parameter.
///
/// A const parameter is passed as itself.
fn named(generics: &Generics, parameters: &[Ident]) -> Tokens {
    let placeholders = generics.type_params().map(|param| placeholder(&param.ident, parameters));
    let consts = generics.const_params().map(|param| &param.ident);
    quote!(named::<#(#placeholders,)* #(#consts),*>)
}

/// A type parameter's stand-in, in `named` and [`ReplaceGenerics`].
fn placeholder(param: &Ident, parameters: &[Ident]) -> syn::Type {
    match parameters.iter().position(|parameter| parameter == param) {
        Some(index) => parse_quote!(_taba::Parameter<#index>),
        None => parse_quote!(()),
    }
}

fn literal(name: &str) -> Tokens {
    quote!(_taba::Shape::Literal(#name))
}

/// A key serde adds, at the variant or struct it's for.
fn required(key: &str, span: Span, shape: Tokens) -> Tokens {
    let location = location(span);
    quote! {
        _taba::Property {
            key: #key,
            location: #location,
            optionality: _taba::Optionality::Required,
            docs: &[],
            shape: #shape,
        }
    }
}

/// Where `span` is in its crate.
///
/// `None` if another crate's macro wrote it, since the source is over there.
fn location(span: Span) -> Tokens {
    let Some(file) = file_in_crate(span) else {
        return quote!(::core::option::Option::None);
    };

    let span = span.unwrap().start();
    let (line, column) = (span.line() as u32, span.column() as u32);
    quote! {
        ::core::option::Option::Some(_taba::Location {
            package: ::core::env!("CARGO_PKG_NAME"),
            version: ::core::env!("CARGO_PKG_VERSION"),
            file: #file,
            line: #line,
            column: #column,
        })
    }
}

fn file_in_crate(span: Span) -> Option<String> {
    let file = span.unwrap().local_file()?;
    let dir = env::var_os("CARGO_MANIFEST_DIR")?;

    // canonicalize to handle symlinks
    let file = fs::canonicalize(file).ok()?;
    let dir = fs::canonicalize(dir).ok()?;
    let file = file.strip_prefix(dir).ok()?;

    let segments: Option<Vec<_>> = file.iter().map(|segment| segment.to_str()).collect();
    Some(segments?.join("/"))
}

fn object(keys: Tokens) -> Tokens {
    quote!(_taba::Shape::Object(&#keys))
}

fn keys(properties: impl IntoIterator<Item = Tokens>, rest: Tokens) -> Tokens {
    let properties = properties.into_iter();
    quote!(_taba::Object { properties: &[#(#properties),*], rest: #rest })
}

fn tagged(tag: &str, variants: impl IntoIterator<Item = Tokens>) -> Tokens {
    let variants = variants.into_iter();
    quote!(_taba::Shape::Tagged { tag: #tag, variants: &[#(#variants),*] })
}

fn untagged(shapes: impl IntoIterator<Item = Tokens>) -> Tokens {
    let shapes = shapes.into_iter();
    quote!(_taba::Shape::Untagged(&[#(#shapes),*]))
}

fn union(shapes: impl IntoIterator<Item = Tokens>) -> Tokens {
    let shapes = shapes.into_iter();
    quote!(_taba::Shape::Union(&[#(#shapes),*]))
}

/// The `#[doc]` values on a type or field, as written.
fn docs(attrs: &[Attribute]) -> Tokens {
    let metas = attrs.iter().filter_map(|attr| attr.meta.require_name_value().ok());
    let values = metas.filter(|meta| meta.path.is_ident("doc")).map(|meta| &meta.value);
    quote!(&[#(#values),*])
}
