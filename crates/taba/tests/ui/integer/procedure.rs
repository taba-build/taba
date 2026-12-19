//! A procedure's `Output` that's a bare 64-bit integer.

use serde::Deserialize;
use taba::{Input, Never, Procedure, Procedures};

#[derive(Deserialize, Input)]
struct CountTodos;

impl Procedure for CountTodos {
    type Output = u64;
    type Error = Never;
}

fn main() {
    Procedures::new().declare::<CountTodos>();
}
