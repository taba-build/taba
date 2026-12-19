//! Procedures, as a types crate declares them.

use alloc::vec::Vec;
use core::marker::PhantomData;

use serde_core::{Serialize, Serializer};

use crate::{
    Output,
    typescript::{HoldsLossyInteger, Named, Request, Shape},
};

#[doc(hidden)]
pub mod __private {
    pub use super::{Declaration, LosslessError, LosslessOutput, Lossy, NotProcedure, ReplyShape};
}

/// What TypeScript can call or iterate.
///
/// TypeScript calls a procedure by its type's path, which a generic type's instantiations share:
///
/// ```rust,ignore
/// #[derive(Deserialize, Input)]
/// struct Find<T> {
///     query: T,
/// }
///
/// #[derive(Deserialize, Input)]
/// struct Id(String);
///
/// // both would be `shop::Find`, sent as `{ query: string }`
/// impl Procedure for Find<String> { ... }
/// impl Procedure for Find<Id> { ... }
/// ```
///
/// To call each instantiation, wrap it in a struct of its own:
///
/// ```rust,ignore
/// #[derive(Deserialize, Input)]
/// struct FindByName(Find<String>);
///
/// #[derive(Deserialize, Input)]
/// struct FindById(Find<Id>);
///
/// impl Procedure for FindByName { ... }
/// impl Procedure for FindById { ... }
/// ```
pub trait Procedure: Request {
    /// What TypeScript gets on success.
    type Output;

    /// What TypeScript gets on error.
    type Error;

    /// Its TypeScript function's name.
    ///
    /// Defaults to its type's name in camelCase.
    const NAME: &'static str = Self::__NAME;
}

/// How a procedure replies with its [`Output`](Procedure::Output).
pub trait IntoReply {
    /// [`Once`] for a call, [`AsyncIter`] for an async iterator.
    type Reply;
}

impl<T: Serialize> IntoReply for T {
    type Reply = Once<T>;
}

impl<T> IntoReply for AsyncIter<T> {
    type Reply = AsyncIter<T>;
}

/// A [`Reply`](IntoReply::Reply) TypeScript can see.
pub trait Reply {
    const SHAPE: ReplyShape;
}

impl<T: Output> Reply for Once<T> {
    const SHAPE: ReplyShape = ReplyShape::Once(T::__SHAPE);
}

impl<T: Output> Reply for AsyncIter<T> {
    const SHAPE: ReplyShape = ReplyShape::AsyncIter(T::__SHAPE);
}

/// A reply, as TypeScript sees it.
#[derive(Debug)]
pub enum ReplyShape {
    /// A call's value.
    Once(Shape),

    /// Each of an async iterator's values.
    AsyncIter(Shape),
}

/// A list of procedures.
#[derive(Debug, Default)]
pub struct Procedures {
    pub(crate) declarations: Vec<Declaration>,
}

/// One procedure in a [`Procedures`] list, as TypeScript sees it.
#[derive(Debug)]
pub struct Declaration {
    /// Its request type's `Named`.
    pub named: fn() -> &'static Named,

    /// Its [`Procedure::NAME`].
    pub function: &'static str,

    /// What it replies with.
    pub reply: &'static ReplyShape,

    /// What it fails with, `never` if it can't.
    pub error: &'static Shape,
}

impl Procedures {
    /// A list with no procedures.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `P`.
    pub fn declare<P: Procedure>(mut self) -> Self
    where
        P::Output: IntoReply<Reply: Reply>,
        P::Error: Output,
    {
        let reply = const { &<<P::Output as IntoReply>::Reply as Reply>::SHAPE };
        let error = const { &<P::Error as Output>::__SHAPE };
        self.declarations.push(Declaration { named: P::named, function: P::NAME, reply, error });
        self
    }

    #[doc(hidden)]
    pub fn __declarations(&self) -> &[Declaration] {
        &self.declarations
    }
}

/// A call's `T`, wrapped so rustc names the bound a handler missed.
#[derive(Debug)]
pub struct Once<T>(PhantomData<T>);

/// An async iterator's `T`s, as a procedure's [`Output`](Procedure::Output).
#[derive(Debug)]
pub struct AsyncIter<T>(PhantomData<T>);

/// An error that can never happen.
#[derive(Debug)]
pub enum Never {}

impl Serialize for Never {
    fn serialize<S: Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        match *self {}
    }
}

impl Output for Never {
    const __SHAPE: Shape = Shape::Never;
}

/// Whether a procedure's `Output` and `Error` hold a [`Shape::LossyInteger`].
///
/// ```rust,ignore
/// impl Procedure for CountTodos {
///     type Output = u64;
///     ...
/// }
///
/// Lossy::<CountTodos>::OUTPUT // true
/// Lossy::<Todo>::OUTPUT       // false, from `NotProcedure`
/// ```
#[derive(Debug)]
pub struct Lossy<P>(PhantomData<P>);

impl<P: Procedure<Output: IntoReply<Reply: Reply>>> Lossy<P> {
    /// Whether `P::Output` holds a [`Shape::LossyInteger`].
    pub const OUTPUT: bool = match &<<P::Output as IntoReply>::Reply as Reply>::SHAPE {
        ReplyShape::Once(shape) | ReplyShape::AsyncIter(shape) => shape.holds_lossy_integer(),
    };
}

impl<P: Procedure<Error: Output>> Lossy<P> {
    /// Whether `P::Error` holds a [`Shape::LossyInteger`].
    pub const ERROR: bool = P::Error::__SHAPE.holds_lossy_integer();
}

/// What the derive reads for a type that isn't a procedure.
pub trait NotProcedure {
    /// `false`, since there's no `Output`.
    const OUTPUT: bool = false;

    /// `false`, since there's no `Error`.
    const ERROR: bool = false;
}

impl<P> NotProcedure for Lossy<P> {}

/// What the derive requires of a procedure's `Output`.
#[diagnostic::on_unimplemented(
    message = "this procedure's `Output` holds a 64-bit integer",
    label = "its `Output` rounds past 2^53 in JavaScript",
    note = "values like `u64::MAX` round out of range and fail to read back",
    note = "if rounding is fine, wrap it in a newtype with `#[taba(allow_precision_loss)]`"
)]
pub trait LosslessOutput {
    /// What the derive's const reads.
    const CHECKED: () = ();
}

#[diagnostic::do_not_recommend]
impl LosslessOutput for HoldsLossyInteger<false> {}

/// What the derive requires of a procedure's `Error`.
#[diagnostic::on_unimplemented(
    message = "this procedure's `Error` holds a 64-bit integer",
    label = "its `Error` rounds past 2^53 in JavaScript",
    note = "values like `u64::MAX` round out of range and fail to read back",
    note = "if rounding is fine, wrap it in a newtype with `#[taba(allow_precision_loss)]`"
)]
pub trait LosslessError {
    /// What the derive's const reads.
    const CHECKED: () = ();
}

#[diagnostic::do_not_recommend]
impl LosslessError for HoldsLossyInteger<false> {}
