# Architecture

Taba is meant to feel native from both sides, then fade into the background. Your editor should work
across the boundary like it does inside one language.

## Types

Rust's JSON reaches TypeScript in plenty of ways, like an HTTP response, a WebSocket message or
taba's own RPC. The types describe it wherever it comes from.

### Why does every type have an `Input`?

Serde reads a type differently than it writes it:

```rust
use serde::{Deserialize, Serialize};
use taba::{Input, Output};

#[derive(Serialize, Deserialize, Output, Input)]
struct Todo {
    #[serde(default)]
    done: bool,

    title: String,
}
```

`serde_json` always writes `done`, but reads a todo without it. One TypeScript type can't say both.
`done: boolean` makes you send a field Rust doesn't need, and `done?: boolean` makes you check a
field Rust always sends. So `Todo` is what Rust writes, and `Todo.Input` is what it reads.

The derives read your Serde attributes with Serde's own parser, so TypeScript sees them the way
`serde_json` does.

### Can TypeScript send back what Rust sent?

Yes. A plain `JSON.parse` rounds a `u64` id past 2<sup>53</sup>, and `JSON.stringify` writes `-0.0`
as `0`. Taba's TypeScript sends both back the way Rust wrote them.

Taba keeps Serde's own limits as they are. An untagged enum still reads as its first matching
variant, from TypeScript or from Rust.

### Why are the names so long?

`app.todos.Todo` is the Rust path `app::todos::Todo`, crate first, so a `Todo` from another module
or crate can't conflict with it.

### Where does the TypeScript come from?

From your compiled Rust. Deriving `Output` or `Input` records the shape of a type's JSON, its docs
and where it's defined. `taba-build` writes the TypeScript from those records. They're what let a
hover show your docs, and go-to-definition take you back to your Rust.

### Why should my formatter skip taba's TypeScript?

So go-to-definition keeps landing on your Rust. It follows a declaration map, which records where
each name sits in the file. If a formatter moves a name, the map still points where it was.

Add taba's TypeScript to your formatter's ignore even when git already ignores it:

```jsonc
// .oxfmtrc.jsonc
{ "ignorePatterns": ["src/bindings"] }
```

Otherwise, your editor experience will degrade.

## RPC

Taba already knows both sides of a call, so it can make the call itself feel native. A procedure is
a function TypeScript awaits, with its request and reply typed from Rust:

```ts
import { addTodo } from "./bindings/app";

const { value: todo } = await addTodo({ title: "ship docs" });
```

Go-to-definition on `addTodo` lands on `AddTodo` in your Rust.

### Why is a procedure a type?

Newtypes are one of Rust's simplest strengths, and a procedure plays to them. Its request is a type
Serde reads like any other, and its handler is an ordinary async function that [destructures] it:

```rust
use serde::Deserialize;
use taba::{Input, Never, Procedure};

#[derive(Deserialize, Input)]
struct AddTodo(Todo);

impl Procedure for AddTodo {
    type Output = Todo;
    type Error = Never;
}

async fn add_todo(AddTodo(todo): AddTodo) -> Result<Todo, Never> {
    Ok(todo)
}
```

Taba's macros are just two derives. `Output` goes beside Serde's `Serialize`, and `Input` beside
`Deserialize`.

### Why does TypeScript call `connect`?

Because taba doesn't know what carries its calls. Your app plugs in a transport with `connect`, and
the TypeScript taba generates is the same for every transport.

[destructures]:
  https://doc.rust-lang.org/book/ch19-01-all-the-places-for-patterns.html#function-parameters
