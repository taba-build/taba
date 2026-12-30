// What an app writes against the client generate writes, which tsc checks like the cases.
// A `// ^` says where go to definition takes the name above it, and a `// ^ source` where go to
// source definition does. `cargo xtask lint` checks both.
import type { Transport } from "@taba-build/rpc";

import { buy, exportSave, ticks } from "./bindings/generate/game/index.js";
import { prices, sell } from "./bindings/generate/game/shop/index.js";
import connect, { type generate } from "./bindings/index.js";
//     ^ source ../../../packages/rpc/src/session.ts export default function [connect]
import { mock, ok } from "./bindings/test/vitest/index.js";
//       ^ bindings/test/vitest/index.d.ts export declare const [mock]
//       ^ source bindings/test/vitest/index.js export const [mock]

export function start(transport: Transport) {
  connect(transport);
  // ^ ../../../packages/rpc/src/session.ts export default function [connect]
}

export async function play(signal: AbortSignal): Promise<generate.game.Cart> {
  //                                                                   ^ ../src/game.rs struct [Cart]
  //                                                                   ^ ../src/game.rs struct [Cart]
  for await (const { value: mine } of ticks({ signal })) {
    if (mine.running) break;
  }
  for await (const price of prices({ signal })) {
    if (price.ok) console.log(price.value);
  }
  const stock: generate.game.shop.Generator.Input = { price: 40 };
  //                         ^ bindings/index.d.ts declare namespace generate.game.[shop]
  //                              ^ ../src/game.rs pub(super) struct [Generator]
  //                              ^ ../src/game.rs pub(super) struct [Generator]
  //                                                  ^ ../src/game.rs pub(super) [price]
  const sold = await sell(stock);
  //                 ^ ../src/game.rs pub(super) struct [Sell]
  if (sold.ok) console.log(sold.value);
  // @ts-expect-error a fallible call's value needs its ok checked
  console.log(sold.value);
  // @ts-expect-error serde_json can't read a shovel as a generator
  await buy("shovel");
  // @ts-expect-error an async iterator needs the signal that ends it
  ticks();
  const order: generate.game.Buy.Input = "drill";
  //                         ^ ../src/game.rs enum [Buy]
  //                             ^ ../src/game.rs enum [Buy]
  const { value: cart } = await buy(order);
  //                            ^ ../src/game.rs enum [Buy]
  const { value: save } = await exportSave();
  //                            ^ ../src/game.rs struct [Export]
  console.log(save);
  return cart;
}

export function read(cart: generate.game.Cart, mine: generate.game.Mine) {
  return [
    cart.pulled_by,
    //   ^ ../src/game.rs [pulled_by]
    mine["gift-note"],
    //    ^ ../src/game.rs [gift_note]
    mine.for_sale[0]?.price,
    //                ^ ../src/game.rs pub(super) [price]
    "rate" in mine && mine.rate,
    //                     ^ ../src/game.rs [rate]
    "Storm" in mine && mine.Storm.strength,
    //                      ^ ../src/game.rs [Storm]
    //                            ^ ../src/game.rs Storm { [strength]
  ];
}

export function happened(event: generate.game.Event) {
  //                                          ^ ../src/game.rs enum [Event]
  //                                          ^ ../src/game.rs enum [Event]
  return event.kind;
}

export function mockBuy() {
  mock(buy, async () => ok({ pulled_by: "mule", drill: 1 }));
  // @ts-expect-error a handler answers like the binding it mocks
  mock(buy, async () => ok("drill"));
}
