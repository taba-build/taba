# @taba-build/rpc

The TypeScript side of [Taba](https://github.com/taba-build/taba)'s RPC. It calls a Rust app's
procedures by name.

```sh
pnpm add @taba-build/rpc
```

```ts
import { asyncIterator, call } from "@taba-build/rpc";

const { value: drills } = await call<number, never>("game::Buy", { generator: "Drill" });

const sold = await call<number, string>("game::Sell", { price: 40 });
if (sold.ok) console.log(sold.value);

const controller = new AbortController();
const ores = asyncIterator<number, never>("game::Ore", null, { signal: controller.signal });
for await (const { value: ore } of ores) {
  console.log(ore);
}

const prices = asyncIterator<number, string>("game::Prices", null, { signal: controller.signal });
for await (const price of prices) {
  if (price.ok) console.log(price.value);
}
```

Each answer is a `Result`. A `never` error erases `ok: false`.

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
