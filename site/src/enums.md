# Enums

A serde enum is a union TypeScript can narrow:

```rust
use serde::{Deserialize, Serialize};
use taba::{Input, Output};

#[derive(Serialize, Deserialize, Output, Input)]
#[serde(tag = "type")]
enum Change {
    Added(Todo),
    Cleared,
    Renamed { from: String, to: String },
}
```

```ts
import type { app } from "./bindings";

function describe(change: app.Change): string {
  switch (change.type) {
    case "Added":
      return `added ${change.title}`;
    case "Cleared":
      return "cleared";
    case "Renamed":
      return `renamed ${change.from} to ${change.to}`;
  }
}
```

TypeScript sees the other [enum representations] as serde writes them too.

[enum representations]: https://serde.rs/enum-representations.html
