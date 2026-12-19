# Other crates' types

Your procedures can take and return types from crates that know nothing of Taba. Only the crate that
defines a type can derive Taba's traits on it, so your crate describes it another way.

## Derived serde impls

Say the `recur` crate (made up) works out when a todo comes back:

```rust
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub enum Repeat {
    Daily,
    Weekly,
    Every { days: u16 },
}
```

Your crate mirrors `Repeat` with serde's [remote] derive, and a field names the mirror in serde's
`with`:

```rust
use serde::{Deserialize, Serialize};
use taba::{Input, Output};

#[derive(Serialize, Deserialize, Output, Input)]
#[serde(remote = "recur::Repeat")]
enum Repeat {
    Daily,
    Weekly,
    Every { days: u16 },
}

#[derive(Serialize, Deserialize, Output, Input)]
struct Todo {
    title: String,

    #[serde(with = "Repeat")]
    repeat: recur::Repeat,
}
```

```ts
import type { app } from "./bindings";

const todo: app.Todo = { title: "water plants", repeat: { Every: { days: 3 } } };
```

## Hand-written serde impls

`#[taba(with = "...")]` describes a field as another type that serde treats the same way. `uuid`
already writes a `Uuid` as a string, so `String` fits:

```rust
#[derive(Serialize, Deserialize, Output, Input)]
struct Todo {
    #[taba(with = "String")]
    id: uuid::Uuid,

    title: String,
}
```

[remote]: https://serde.rs/remote-derive.html
