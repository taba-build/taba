//! TypeScript bindings for `e2e/stdio`.

use taba_build::TypeScript;

fn main() {
    TypeScript::new().package(stdio::procedures()).write().unwrap();
}
