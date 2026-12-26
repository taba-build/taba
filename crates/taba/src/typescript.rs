//! What serde_json writes and reads, as TypeScript sees it.
//!
//! [`Output`] is what TypeScript receives, and [`Input`] is what it may send. Each impl holds a
//! [`Shape`] as const data. A derived type is one [`Named`] that other shapes refer to.
//! Only the derives and the impls here build shapes, so they're hidden.
//!
//! JavaScript rounds a 64-bit integer past 2<sup>53</sup>, so one fails to compile without
//! `#[taba(allow_precision_loss)]`. A map key is fine, since it travels as a string.
//!
//! A [`RawValue`] fails every read inside an untagged or internally tagged enum, or a flattened
//! field, though its declaration accepts any JSON. Use [`Value`] there.
//!
//! [`RawValue`]: ::serde_json::value::RawValue
//! [`Value`]: ::serde_json::Value

use alloc::{
    boxed::Box,
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};
use core::{fmt::Debug, hash::Hash, marker::PhantomData};

#[doc(hidden)]
pub mod __private {
    pub use super::{
        Direction, HoldsBigInt, Input, Location, Lossless, Mark, Named, Object, Optionality,
        Output, Parameter, Placeholder, Property, Request, Rest, Shape, Variant,
    };
}

/// One JSON shape.
#[derive(Debug)]
pub enum Shape {
    /// `boolean`.
    Boolean,

    /// An integer that `number` holds exactly.
    ///
    /// A `u32` never goes past [`Number.MAX_SAFE_INTEGER`], but a `u64` can.
    ///
    /// [`Number.MAX_SAFE_INTEGER`]: https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Number/MAX_SAFE_INTEGER
    Integer,

    /// An integer that can be too big for `number`, like a `u64`.
    BigInt,

    /// A float, which can be `-0`.
    ///
    /// `JSON.stringify` writes `-0` as `0`, which loses the sign.
    Float,

    /// Any JSON number, integer or float.
    Number,

    /// A marked field or type.
    Marked(Mark, &'static Shape),

    /// `string`.
    String,

    /// `null`.
    Null,

    /// No value.
    Never,

    /// A string literal type.
    Literal(&'static str),

    /// A homogeneous array.
    Array(&'static Shape),

    /// A fixed-length array.
    Tuple(&'static [Shape]),

    /// An object with any string keys, e.g. TypeScript's `Record<string, number>`.
    Record(&'static Shape),

    /// An object with fixed keys.
    Object(&'static Object),

    /// Any one of these.
    Union(&'static [Shape]),

    /// An enum with `#[serde(untagged)]`.
    ///
    /// Serde reads it as the first of these that fits.
    Untagged(&'static [Shape]),

    /// An enum with `#[serde(tag = "...")]`.
    Tagged {
        /// The tag's key, e.g. `kind` in `{ kind: "Added", title: "buy milk" }`.
        tag: &'static str,

        /// The enum's variants.
        variants: &'static [Variant],
    },

    /// One of its [`Named`]'s parameters, by position.
    Parameter(usize),

    /// A named type, declared once, with its arguments.
    ///
    /// A `fn` because references can form cycles, and a const like `__SHAPE` can't hold one.
    Reference(fn() -> &'static Named, &'static [Shape]),
}

impl Shape {
    /// Whether JavaScript could round one of its integers.
    ///
    /// If so, a field or type needs `#[taba(allow_precision_loss)]` to compile.
    pub const fn holds_bigint(&self) -> bool {
        match self {
            Shape::BigInt => true,
            Shape::Array(item) | Shape::Record(item) => item.holds_bigint(),
            Shape::Tuple(shapes) | Shape::Union(shapes) | Shape::Untagged(shapes) => {
                any_bigint(shapes)
            }

            // the `u64` in `Page<u64>`, since `Page`'s own fields are checked when it's derived
            Shape::Reference(_, arguments) => any_bigint(arguments),

            Shape::Object(object) => object.holds_bigint(),
            Shape::Tagged { variants, .. } => {
                let mut index = 0;
                while index < variants.len() {
                    if variants[index].object.holds_bigint() {
                        return true;
                    }
                    index += 1;
                }

                false
            }

            // purposefully exhaustive
            Shape::Boolean
            | Shape::Integer
            | Shape::Float
            | Shape::Number
            | Shape::Marked(Mark::AllowPrecisionLoss, _)
            | Shape::String
            | Shape::Null
            | Shape::Never
            | Shape::Literal(_)
            | Shape::Parameter(_) => false,
        }
    }
}

const fn any_bigint(shapes: &[Shape]) -> bool {
    let mut index = 0;
    while index < shapes.len() {
        if shapes[index].holds_bigint() {
            return true;
        }
        index += 1;
    }

    false
}

/// A `#[taba(...)]` attribute on a field or type.
#[derive(Clone, Copy, Debug)]
pub enum Mark {
    /// `#[taba(allow_precision_loss)]`.
    ///
    /// Integers like `u64` can go past 2<sup>53</sup>, where JavaScript's `number` starts rounding.
    /// This allows them anyway.
    AllowPrecisionLoss,
}

/// An object's keys.
#[derive(Debug)]
pub struct Object {
    /// Its keys, in [`serde`]'s order.
    pub properties: &'static [Property],

    /// Its other keys.
    pub rest: Rest,
}

impl Object {
    const fn holds_bigint(&self) -> bool {
        let mut index = 0;
        while index < self.properties.len() {
            if self.properties[index].shape.holds_bigint() {
                return true;
            }
            index += 1;
        }

        match self.rest {
            Rest::Flattened(shapes) => any_bigint(shapes),
            Rest::Ignored | Rest::Rejected => false,
        }
    }
}

/// One variant of a [`Shape::Tagged`].
#[derive(Debug)]
pub struct Variant {
    /// The tag's value, e.g. `Added` in `{ kind: "Added", title: "buy milk" }`.
    pub name: &'static str,

    /// The variant's name in the Rust source.
    pub location: Option<Location>,

    /// The other keys, e.g. `title` in `{ kind: "Added", title: "buy milk" }`.
    pub object: Object,
}

/// What [`serde`] does with an [`Object`]'s other keys.
#[derive(Debug)]
pub enum Rest {
    /// Ignores them.
    Ignored,

    /// Rejects them, under `deny_unknown_fields`.
    Rejected,

    /// They're the keys of these flattened shapes.
    ///
    /// Each is a `#[serde(flatten)]` field, or an internally tagged newtype variant's value. A
    /// `null` adds none, which is what a flattened `None` writes.
    Flattened(&'static [Shape]),
}

/// One key of an [`Object`].
#[derive(Debug)]
pub struct Property {
    /// The field's `#[doc]` values, like [`Named::docs`].
    pub docs: &'static [&'static str],

    /// The key, as [`serde`] names it.
    pub key: &'static str,

    /// The field's name in the Rust source, or its variant's or struct's for a key serde adds.
    pub location: Option<Location>,

    /// Whether the key may be missing.
    pub optionality: Optionality,

    /// The value's shape.
    pub shape: Shape,
}

/// Where a name is in its crate, for go-to-definition.
///
/// [`core::panic::Location`] can hold an absolute path, which changes between machines.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "derive", derive(serde::Serialize, taba::Output))]
pub struct Location {
    /// Its crate's name in `cargo metadata`, which finds its directory.
    pub package: &'static str,

    /// A build can have two versions of the same crate.
    pub version: &'static str,

    /// From the crate's directory, like `src/lib.rs`.
    pub file: &'static str,

    /// 1-based.
    pub line: u32,

    /// 1-based, in characters.
    pub column: u32,
}

/// Whether an [`Object`]'s key may be missing.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Optionality {
    /// `key: T`.
    Required,

    /// `key?: T`.
    Optional,
}

/// A type the derives describe, where it's defined.
#[derive(Debug)]
pub struct Named {
    /// Its `#[doc]` values, as written.
    ///
    /// Each `///` line is one value, still led by the space after the slashes.
    pub docs: &'static [&'static str],

    /// Which way its JSON goes.
    pub direction: Direction,

    /// Its name in the Rust source, or `None` for a type from taba or another crate's macro.
    pub location: Option<Location>,

    /// Its module, from [`module_path!`].
    pub module_path: &'static str,

    /// Its Rust name.
    pub name: &'static str,

    /// The type parameters its TypeScript declaration takes, in order.
    pub parameters: &'static [&'static str],

    /// Its shape, with a [`Shape::Parameter`] where each type parameter goes.
    pub shape: Shape,
}

impl Named {
    /// Its path, crate first, which TypeScript calls a procedure by.
    pub fn path(&self) -> String {
        format!("{}::{}", self.module_path, self.name)
    }

    /// Each name in its module's path, crate first and without any `r#`.
    pub fn module(&self) -> Vec<&'static str> {
        let names = self.module_path.split("::");
        // `module_path!` keeps the `r#` of a module named after a keyword
        names.map(|name| name.strip_prefix("r#").unwrap_or(name)).collect()
    }
}

/// Which way a type's JSON goes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Direction {
    /// [`serde_json`](::serde_json) writes it.
    Output,

    /// [`serde_json`](::serde_json) reads it.
    Input,
}

/// What serde_json writes for `Self`.
#[diagnostic::on_unimplemented(
    note = "derive `Output` alongside `Serialize`",
    note = "a type from another crate takes `#[taba(with = \"...\")]` on its field"
)]
pub trait Output {
    #[doc(hidden)]
    const __SHAPE: Shape;

    /// Its shape inside an internally tagged newtype variant.
    #[doc(hidden)]
    const __TAGGED: Shape = Self::__SHAPE;
}

/// What serde_json reads as `Self`.
#[diagnostic::on_unimplemented(
    note = "derive `Input` alongside `Deserialize`",
    note = "a type from another crate takes `#[taba(with = \"...\")]` on its field"
)]
pub trait Input {
    /// Whether a struct field of this type may be missing when read.
    #[doc(hidden)]
    const __OPTIONALITY: Optionality = Optionality::Required;

    #[doc(hidden)]
    const __SHAPE: Shape;

    /// Its shape inside an internally tagged newtype variant.
    #[doc(hidden)]
    const __TAGGED: Shape = Self::__SHAPE;
}

/// An [`Input`] that isn't generic.
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't be a procedure",
    label = "a procedure derives `Input` and isn't generic",
    note = "to call one instantiation of a generic type, wrap it in a struct of its own"
)]
pub trait Request {
    /// Its default [`Procedure::NAME`](crate::Procedure::NAME).
    #[doc(hidden)]
    const __NAME: &'static str;

    /// Its declaration.
    fn named() -> &'static Named;
}

macro_rules! both {
    ($shape:expr, $($ty:ty),+) => {$(
        impl Output for $ty {
            const __SHAPE: Shape = $shape;
        }

        impl Input for $ty {
            const __SHAPE: Shape = $shape;
        }
    )+};
}

both!(Shape::Boolean, bool);
both!(Shape::Integer, u8, u16, u32, i8, i16, i32);
both!(Shape::BigInt, u64, usize, i64, isize);
both!(Shape::String, String, char);
both!(Shape::Null, ());

macro_rules! float {
    ($($ty:ty),+) => {$(
        /// Nullable because JSON doesn't represent `NaN` or infinity.
        impl Output for $ty {
            const __SHAPE: Shape = Shape::Union(&[Shape::Float, Shape::Null]);
        }

        impl Input for $ty {
            const __SHAPE: Shape = Shape::Float;
        }
    )+};
}

float!(f32, f64);

impl<T: ?Sized> Output for PhantomData<T> {
    const __SHAPE: Shape = Shape::Null;
}

impl<T: ?Sized> Input for PhantomData<T> {
    const __SHAPE: Shape = Shape::Null;
}

impl Output for str {
    const __SHAPE: Shape = Shape::String;
}

impl<T: Output + ?Sized> Output for &T {
    const __SHAPE: Shape = T::__SHAPE;
}

impl<T: Output + ?Sized> Output for Box<T> {
    const __SHAPE: Shape = T::__SHAPE;
}

impl<T: Input> Input for Box<T> {
    const __OPTIONALITY: Optionality = T::__OPTIONALITY;
    const __SHAPE: Shape = T::__SHAPE;

    // `T::__TAGGED` would cycle on recursive types
    const __TAGGED: Shape = T::__SHAPE;
}

impl<T: Output> Output for Option<T> {
    const __SHAPE: Shape = Shape::Union(&[T::__SHAPE, Shape::Null]);

    // serde can't write one beside a tag
    const __TAGGED: Shape = Shape::Never;
}

impl<T: Input> Input for Option<T> {
    const __OPTIONALITY: Optionality = Optionality::Optional;
    const __SHAPE: Shape = Shape::Union(&[T::__SHAPE, Shape::Null]);

    // serde never reads one beside a tag as `None`
    const __TAGGED: Shape = T::__TAGGED;
}

impl<T: Output> Output for [T] {
    const __SHAPE: Shape = Shape::Array(&T::__SHAPE);
}

macro_rules! generic {
    ($shape:expr, $($ty:ident),+) => {$(
        impl<T: Output> Output for $ty<T> {
            const __SHAPE: Shape = $shape;
        }

        impl<T: Input> Input for $ty<T> {
            const __SHAPE: Shape = $shape;
        }
    )+};
}

generic!(Shape::Array(&T::__SHAPE), Vec, BTreeSet);

impl<T: Output, const N: usize> Output for [T; N] {
    const __SHAPE: Shape = Shape::Tuple(&[T::__SHAPE; N]);
}

impl<T: Input, const N: usize> Input for [T; N] {
    const __SHAPE: Shape = Shape::Tuple(&[T::__SHAPE; N]);
}

macro_rules! tuples {
    () => {};
    ($first:ident $(, $rest:ident)*) => {
        impl<$first: Output $(, $rest: Output)*> Output for ($first, $($rest),*) {
            const __SHAPE: Shape = Shape::Tuple(&[$first::__SHAPE $(, $rest::__SHAPE)*]);
        }

        impl<$first: Input $(, $rest: Input)*> Input for ($first, $($rest),*) {
            const __SHAPE: Shape = Shape::Tuple(&[$first::__SHAPE $(, $rest::__SHAPE)*]);
        }

        tuples!($($rest),*);
    };
}

tuples!(A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P); // 16

/// A map key [`serde_json`](::serde_json) writes as a string.
///
/// Integer keys are exact as digit strings, including 64 and 128 bit.
#[diagnostic::on_unimplemented(note = "a key is a string, `char`, `bool` or integer")]
pub trait Key {}

macro_rules! key {
    ($($ty:ty),+) => {$(impl Key for $ty {})+};
}

key!(String, char, bool);
key!(u8, u16, u32, u64, u128, usize);
key!(i8, i16, i32, i64, i128, isize);

impl<K: Key, V: Output> Output for BTreeMap<K, V> {
    const __SHAPE: Shape = Shape::Record(&V::__SHAPE);
}

impl<K: Key, V: Input> Input for BTreeMap<K, V> {
    const __SHAPE: Shape = Shape::Record(&V::__SHAPE);
}

/// A placeholder for the `N`th of a [`Named`]'s parameters.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Parameter<const N: usize>;

impl<const N: usize> Output for Parameter<N> {
    const __SHAPE: Shape = Shape::Parameter(N);
}

impl<const N: usize> Input for Parameter<N> {
    const __SHAPE: Shape = Shape::Parameter(N);
}

impl<const N: usize> Key for Parameter<N> {}

/// [`Shape::holds_bigint`]'s answer as a type, so a failed check is a trait error.
#[derive(Debug)]
pub struct HoldsBigInt<const HOLDS: bool>;

/// A field or type whose integers JavaScript won't round, unless it's allowed to.
#[diagnostic::on_unimplemented(
    message = "this type holds a 64-bit integer",
    label = "rounds past 2^53 in JavaScript",
    note = "values like `u64::MAX` round out of range and fail to read back",
    note = "if rounding is fine, allow it with `#[taba(allow_precision_loss)]` on the field or type"
)]
pub trait Lossless {
    /// What the derive's const reads.
    const CHECKED: () = ();
}

#[diagnostic::do_not_recommend]
impl Lossless for HoldsBigInt<false> {}

/// Everything a [`Parameter`] implements.
///
/// A field type can ask only these of a type parameter.
pub trait Placeholder: Output + Input + Key + Copy + Debug + Default + Hash + Ord {}

impl<const N: usize> Placeholder for Parameter<N> {}

mod serde_json {
    use ::serde_json::{Map, Number, Value, value::RawValue};

    use super::*;

    both!(Shape::Number, Number);

    macro_rules! value {
        ($trait:ident) => {
            impl $trait for Value {
                const __SHAPE: Shape = Shape::Reference(
                    || &Named {
                        docs: &[],
                        direction: Direction::$trait,
                        location: None,
                        module_path: "serde_json::value",
                        name: "Value",
                        parameters: &[],
                        shape: Shape::Union(&[
                            Shape::Null,
                            Shape::Boolean,
                            Shape::Number,
                            Shape::String,
                            Shape::Array(&<Value as $trait>::__SHAPE),
                            Shape::Record(&<Value as $trait>::__SHAPE),
                        ]),
                    },
                    &[],
                );
            }

            impl $trait for Map<String, Value> {
                const __SHAPE: Shape = Shape::Record(&<Value as $trait>::__SHAPE);
            }
        };
    }

    value!(Output);
    value!(Input);

    impl Output for RawValue {
        const __SHAPE: Shape = <Value as Output>::__SHAPE;
    }

    impl Input for Box<RawValue> {
        const __SHAPE: Shape = <Value as Input>::__SHAPE;
    }

    impl Input for &RawValue {
        const __SHAPE: Shape = <Value as Input>::__SHAPE;
    }
}

#[cfg(feature = "std")]
mod std {
    use std::collections::{HashMap, HashSet};

    use super::{Input, Key, Output, Shape};

    impl<T: Output, S> Output for HashSet<T, S> {
        const __SHAPE: Shape = Shape::Array(&T::__SHAPE);
    }

    impl<T: Input, S> Input for HashSet<T, S> {
        const __SHAPE: Shape = Shape::Array(&T::__SHAPE);
    }

    impl<K: Key, V: Output, S> Output for HashMap<K, V, S> {
        const __SHAPE: Shape = Shape::Record(&V::__SHAPE);
    }

    impl<K: Key, V: Input, S> Input for HashMap<K, V, S> {
        const __SHAPE: Shape = Shape::Record(&V::__SHAPE);
    }
}
