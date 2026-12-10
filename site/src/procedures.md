# Procedures

A procedure is a type TypeScript can call. `AddTodo` never errors, and `CompleteTodo` can:

```rust
use serde::{Deserialize, Serialize};
use taba::{Input, Never, Output, Procedure};

/// Adds a todo.
#[derive(Deserialize, Input)]
struct AddTodo(Todo);

impl Procedure for AddTodo {
    type Output = Todo;
    type Error = Never;
}

/// Marks a todo done.
#[derive(Deserialize, Input)]
struct CompleteTodo {
    title: String,
}

/// Why a todo can't be completed.
#[derive(Serialize, Output)]
enum CompleteTodoError {
    NotFound,
    AlreadyDone,
}

impl Procedure for CompleteTodo {
    type Output = Todo;
    type Error = CompleteTodoError;
}
```

Only `completeTodo` needs its `ok` checked:

```ts
import { addTodo, completeTodo } from "./bindings/app";

const { value: todo } = await addTodo({ title: "ship docs" });
console.log(todo);

const completed = await completeTodo({ title: "ship docs" });
if (completed.ok) {
  console.log(completed.value);
} else {
  console.error(completed.error);
}
```

## Async iterators

A procedure replies more than once through an [`AsyncIter`]:

```rust
use taba::AsyncIter;

/// Each todo as it changes.
#[derive(Deserialize, Input)]
struct WatchTodos;

impl Procedure for WatchTodos {
    type Output = AsyncIter<Todo>;
    type Error = Never;
}
```

```ts
import { watchTodos } from "./bindings/app";

const watching = new AbortController();
for await (const { value: todo } of watchTodos({ signal: watching.signal })) {
  console.log(todo.title);
}
```

[`AsyncIter`]: api/taba/struct.AsyncIter.html
