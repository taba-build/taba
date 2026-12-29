# Testing

We test Rust with `cargo test` and TypeScript with [Vitest]. End-to-end (e2e) tests also use Vitest,
but call Rust using Taba.

```text
await addTodo() --> transport  <-->  transport --> AddTodo's handler

|----- TypeScript tests ----|        |--------- Rust tests --------|
|--------------------------- e2e tests ----------------------------|
```

The transport gets a call to Rust and back. In `e2e/stdio`, Vitest starts a small Rust program and
sends it calls over stdin, then reads the answers from stdout.

```sh
cargo xtask test # everything
cargo test       # only Rust, doesn't need Node
pnpm test        # TypeScript and e2e
```

## Where tests go

| when testing                                                  | put it in               |
| ------------------------------------------------------------- | ----------------------- |
| how a Rust file works, private items included                 | the bottom of that file |
| how a TypeScript file works                                   | a `.test.ts` next to it |
| a crate through its public API, like an app would             | the crate's `tests/`    |
| the error rustc gives for a mistake                           | `crates/taba/tests/ui`  |
| both sides of a call, like an abort stopping its Rust handler | `e2e/stdio`             |

## Compile errors

[trybuild] tests the errors rustc gives when someone misuses Taba, like a handler whose future isn't
`Send`. It compiles each `.rs` file in `crates/taba/tests/ui` and compares the error to the
`.stderr` file next to it.

```sh
# check the errors
cargo xtask ui

# update the `.stderr` files
TRYBUILD=overwrite cargo xtask ui
```

After an update, make sure each error still says what's wrong with the code.

The `.stderr` files hold beta's errors, which gives us about six weeks to update or improve one
before it reaches stable. The downside is that a new beta can break these tests on a pull request
that didn't touch them. That's why the `beta` check isn't required to merge.

[trybuild]: https://docs.rs/trybuild
[Vitest]: https://vitest.dev
