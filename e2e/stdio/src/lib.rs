//! Procedures for our TypeScript tests to call.

use serde::Deserialize;
use serde_json::Value;
use taba::{AsyncIter, Input, Never, Procedure, Procedures};

/// Answers with the value it's given.
#[derive(Debug, Deserialize, Input)]
pub struct Echo(pub Value);

impl Procedure for Echo {
    type Output = Value;
    type Error = Never;
}

/// Answers with the error it's given.
#[derive(Debug, Deserialize, Input)]
pub struct Fail(pub Value);

impl Procedure for Fail {
    type Output = Value;
    type Error = Value;
}

/// Gives each value, then `error`.
#[derive(Debug, Deserialize, Input)]
pub struct EchoIter {
    /// Given in this order.
    pub values: Vec<Value>,

    /// What it ends with.
    pub error: Value,
}

impl Procedure for EchoIter {
    type Output = AsyncIter<Value>;
    type Error = Value;
}

/// Never answers.
#[derive(Debug, Deserialize, Input)]
pub struct Hang;

impl Procedure for Hang {
    type Output = ();
    type Error = Never;
}

/// Gives one value, then never another.
#[derive(Debug, Deserialize, Input)]
pub struct HangIter;

impl Procedure for HangIter {
    type Output = AsyncIter<()>;
    type Error = Never;
}

/// Answers once a [`Hang`] starts.
#[derive(Debug, Deserialize, Input)]
pub struct WaitForStart;

impl Procedure for WaitForStart {
    type Output = ();
    type Error = Never;
}

/// Answers once a [`Hang`] or [`HangIter`] is dropped.
#[derive(Debug, Deserialize, Input)]
pub struct WaitForDrop;

impl Procedure for WaitForDrop {
    type Output = ();
    type Error = Never;
}

/// Exits without answering.
#[derive(Debug, Deserialize, Input)]
pub struct Exit;

impl Procedure for Exit {
    type Output = ();
    type Error = Never;
}

/// Panics with the message it's given.
#[derive(Debug, Deserialize, Input)]
pub struct Panic(pub String);

impl Procedure for Panic {
    type Output = ();
    type Error = Never;
}

/// Panics with the message it's given, before giving any value.
#[derive(Debug, Deserialize, Input)]
pub struct PanicIter(pub String);

impl Procedure for PanicIter {
    type Output = AsyncIter<()>;
    type Error = Never;
}

/// Every procedure, for the router and the TypeScript client.
pub fn procedures() -> Procedures {
    Procedures::new()
        .declare::<Echo>()
        .declare::<Fail>()
        .declare::<EchoIter>()
        .declare::<Hang>()
        .declare::<HangIter>()
        .declare::<WaitForStart>()
        .declare::<WaitForDrop>()
        .declare::<Exit>()
        .declare::<Panic>()
        .declare::<PanicIter>()
}
