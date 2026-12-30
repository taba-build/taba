//! The TypeScript client for the conformance tests.

fn main() {
    generate::game::client().write().unwrap();
}
