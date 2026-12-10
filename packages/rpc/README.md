# @taba-build/rpc

The TypeScript side of [Taba](https://github.com/taba-build/taba)'s RPC.
[`taba-build`](https://crates.io/crates/taba-build) writes a client that calls a Rust app's
procedures through it.

```sh
pnpm add @taba-build/rpc
```

```ts
import { addTodo, completeTodo, watchTodos } from "./bindings/app";

const { value: todo } = await addTodo({ title: "ship docs" });
console.log(todo);

const completed = await completeTodo({ title: "ship docs" });
if (completed.ok) console.log(completed.value);

const watching = new AbortController();
for await (const { value: changed } of watchTodos({ signal: watching.signal })) {
  console.log(changed.title);
}
```

Each procedure resolves to a `Result`. A `never` error erases `ok: false`.

```ts
export type Result<T, E> =
  | { ok: true; value: T }
  | ([E] extends [never] ? never : { ok: false; error: E });
```

TypeScript needs a session from a Taba backend, such as the
[`taba-tauri`](https://crates.io/crates/taba-tauri) crate in a Tauri app. Without one, each function
throws "taba can't find its session".

---

<sup>Licensed under either of <a href="LICENSE-APACHE">Apache License, Version 2.0</a> or
<a href="LICENSE-MIT">MIT license</a> at your option.</sup> <br /> <sub>Unless you explicitly state
otherwise, any contribution intentionally submitted for inclusion in this crate by you, as defined
in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or
conditions.</sub>

<sub>Tauri is a trademark of The Tauri Programme within the Commons Conservancy. Taba is **not** an
official Tauri project.</sub>
