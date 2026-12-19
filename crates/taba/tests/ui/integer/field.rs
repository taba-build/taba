//! A 64-bit integer in a field without `#[taba(allow_precision_loss)]`.

use serde::Serialize;
use taba::Output;

#[derive(Serialize, Output)]
struct TodoStats {
    created: u64,
}

fn main() {}
