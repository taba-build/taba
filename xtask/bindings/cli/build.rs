//! TypeScript types for `packages/cli`.

use taba_build::{
    // WARNING: `__private` isn't public API, don't use it outside this repo
    __private::Client,
    TypeScript,
};

fn main() {
    TypeScript::new().output::<Client>().write().unwrap();
}
