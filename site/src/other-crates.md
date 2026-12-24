# Other crates' types

Rust's [orphan rule] keeps you from deriving Taba's traits on another crate's type, just like
Serde's. Describe its JSON in your crate instead.

## Copy the definition

Taba leans on Serde's [remote] derive. Say `other_crate` has a `Duration`:

```rust
pub struct Duration {
    pub secs: u32,
    pub nanos: u32,
}
```

Copy it into your crate and name the copy in the field's `with`:

```rust
use serde::{Deserialize, Serialize};
use taba::{Input, Output};

#[derive(Serialize, Deserialize, Output, Input)]
#[serde(remote = "other_crate::Duration")]
struct Duration {
    secs: u32,
    nanos: u32,
}

#[derive(Serialize, Deserialize, Output, Input)]
struct Process {
    command_line: String,

    #[serde(with = "Duration")]
    wall_time: other_crate::Duration,
}
```

Notably, that only used `serde` attributes, and Serde gives a compile error on mismatched fields.
The TypeScript:

```ts
import type { app } from "./bindings";

const process: app.Process = {
  command_line: "cargo test",
  wall_time: { secs: 42, nanos: 0 },
};
```

## Name a type with the same JSON

`#[taba(with = "...")]` describes a field as another type that Serde treats the same way. `uuid`
already writes a `Uuid` as a string, so `String` fits:

```rust
#[derive(Serialize, Deserialize, Output, Input)]
struct Todo {
    #[taba(with = "String")]
    id: uuid::Uuid,

    title: String,
}
```

Nothing checks that the JSON matches, so use `remote` when you can.

[orphan rule]: https://doc.rust-lang.org/reference/items/implementations.html#orphan-rules
[remote]: https://serde.rs/remote-derive.html
