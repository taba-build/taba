import type * as $ from "./bindings/index.js";

// `Mine` as JSON.parse reads it from serde_json
void ([
  {
    ore: { copper: 12 },
    hauls: [
      ["drill", 1.5],
      ["furnace", null],
    ],
    for_sale: [{ price: 40 }],
    deeper: {
      ore: {},
      hauls: [],
      for_sale: [],
      deeper: null,
      running: false,
      survey: null,
      "gift-note": "",
      Clear: null,
      incoming: [],
      last_digger: { raw: 0, kind: null },
      dug: 0,
      age: 0,
    },
    running: true,
    survey: { depth: 3, veins: ["copper"] },
    "gift-note": "for the drill",
    rate: 2,
    Storm: { strength: 4 },
    incoming: [{ eta: 2, price: 40, next: { eta: 5, price: 60, next: null } }],
    last_digger: { raw: 1, kind: null },
    dug: 1200,
    age: 7,
  },
] satisfies $.generate.game.Mine[]);

// `Buy` as serde_json reads it
void ([
  "drill",
  // @ts-expect-error serde_json: data did not match any variant of untagged enum Buy
  "shovel",
  { generator: "furnace", note: { from: "the shop" } },
  { generator: "furnace", extra: 2, note: null },
  // @ts-expect-error serde_json: data did not match any variant of untagged enum Buy
  { generator: "furnace" },
  { eta: 3, price: 40, next: { eta: 1, price: 60 } },
  // @ts-expect-error serde_json: data did not match any variant of untagged enum Buy
  { eta: 3 },
] satisfies $.generate.game.Buy.Input[]);

// `Cart` as JSON.parse reads it from serde_json
void ([{ pulled_by: "mule", copper: 3 }, { pulled_by: 7 }] satisfies $.generate.game.Cart[]);

// `Cart` as serde_json reads it
void ([
  { pulled_by: "mule", copper: 3 },
  // @ts-expect-error serde_json: invalid type: integer `7`, expected a string at line 1 column 14
  { pulled_by: 7 },
  // @ts-expect-error serde_json: invalid type: string "lots", expected u32 at line 1 column 36
  { pulled_by: "mule", copper: "lots" },
] satisfies $.generate.game.Cart.Input[]);

// `Claim` as JSON.parse reads it from serde_json
void ([{ owner: "ana", copper: "rich" }] satisfies $.generate.game.Claim[]);

// `Claim` as serde_json reads it
void ([
  { owner: "ana" },
  // @ts-expect-error serde_json: invalid type: integer `1`, expected a string at line 1 column 26
  { owner: "ana", copper: 1 },
] satisfies $.generate.game.Claim.Input[]);

// `Train` as JSON.parse reads it from serde_json
void ([{ engine: 5, load: 2 }] satisfies $.generate.game.Train[]);

// `Train` as serde_json reads it
void ([
  { engine: "steam", load: 2, copper: 3 },
  // @ts-expect-error serde_json: invalid type: string "x", expected u32 at line 1 column 40
  { engine: "steam", load: 2, copper: "x" },
] satisfies $.generate.game.Train.Input[]);

// `Stockpile` as JSON.parse reads it from serde_json
void ([{ rate: 1, copper: 2 }] satisfies $.generate.game.Stockpile[]);

// `Stockpile` as serde_json reads it
void ([
  { rate: 1, copper: 2 },
  // @ts-expect-error serde_json: missing field `rate` at line 1 column 12
  { copper: 2 },
] satisfies $.generate.game.Stockpile.Input[]);

// `Hold` as JSON.parse reads it from serde_json
void ([{ owner: "ana" }, { owner: "ana", copper: 1 }] satisfies $.generate.game.Hold[]);

// `Hold` as serde_json reads it
void ([{ owner: "ana" }, { owner: "ana", copper: 1 }] satisfies $.generate.game.Hold.Input[]);

// `Inventory` as JSON.parse reads it from serde_json
void ([{ copper: 3 }] satisfies $.generate.game.Inventory[]);

// `Inventory` as serde_json reads it
void ([
  { copper: 3 },
  // @ts-expect-error serde_json: invalid type: string "lots", expected u32 at line 1 column 17
  { copper: "lots" },
] satisfies $.generate.game.Inventory.Input[]);

// `Notebook` as JSON.parse reads it from serde_json
void ([{ author: "ana", copper: "seen twice" }] satisfies $.generate.game.Notebook[]);

// `Notebook` as serde_json reads it
void ([
  { author: "ana", copper: "seen", tin: [1] },
  // @ts-expect-error serde_json: invalid type: integer `5`, expected a string at line 1 column 11
  { author: 5 },
] satisfies $.generate.game.Notebook.Input[]);

// `Sighting` as JSON.parse reads it from serde_json
void ([{ ore: "copper", depth: 3 }, { ore: "copper" }] satisfies $.generate.game.Sighting[]);

// `Sighting` as serde_json reads it
void ([
  { ore: "tin", depth: 3, wet: true },
  // @ts-expect-error serde_json: invalid type: integer `5`, expected a string at line 1 column 8
  { ore: 5, depth: 3 },
] satisfies $.generate.game.Sighting.Input[]);

// `Forecast` as JSON.parse reads it from serde_json
void ([
  { tick: 1, Clear: null },
  { tick: 1, Storm: { strength: 2 }, rate: 3 },
] satisfies $.generate.game.Forecast[]);

// `Forecast` as serde_json reads it
void ([
  { tick: 1, Clear: null },
  { tick: 1, Storm: { strength: 2 }, rate: 3 },
  // @ts-expect-error serde_json: invalid type: string "Clear", expected unit at line 1 column 26
  { tick: 1, Clear: "Clear" },
] satisfies $.generate.game.Forecast.Input[]);

// `Parcel` as JSON.parse reads it from serde_json
void ([{ weight: 1 }] satisfies $.generate.game.Parcel<$.generate.game.Calm>[]);

// `Parcel` as JSON.parse reads it from serde_json
void ([{ weight: 1, Clear: null }] satisfies $.generate.game.Parcel<$.generate.game.Weather>[]);

// `Parcel` as JSON.parse reads it from serde_json
void ([
  { weight: 1 },
  { weight: 1, rate: 3 },
] satisfies $.generate.game.Parcel<$.generate.game.Boost | null>[]);

// `Parcel` as JSON.parse reads it from serde_json
void ([{ weight: 1, from: "ana" }] satisfies $.generate.game.Parcel<$.serde_json.value.Value>[]);

// `Parcel` as serde_json reads it
void ([{ weight: 1 }] satisfies $.generate.game.Parcel.Input<$.generate.game.Calm.Input>[]);

// `Parcel` as serde_json reads it
void ([
  { weight: 1, Clear: null },
] satisfies $.generate.game.Parcel.Input<$.generate.game.Weather.Input>[]);

// `Parcel` as serde_json reads it
void ([{ weight: 1 }] satisfies $.generate.game.Parcel.Input<$.generate.game.Boost.Input | null>[]);

// `Parcel` as serde_json reads it
void ([
  { weight: 1, from: "ana" },
] satisfies $.generate.game.Parcel.Input<$.serde_json.value.Value.Input>[]);

// `Event` as JSON.parse reads it from serde_json
void ([
  { kind: "Bought", price: 40 },
  { kind: "Sold", copper: 3 },
  { kind: 3 },
  { kind: "Calmed" },
  { kind: "Changed", Clear: null },
  { kind: "Surveyed", top: 2, bottom: 7 },
] satisfies $.generate.game.Event[]);

// `Event` as serde_json reads it
void ([
  { kind: "Bought", price: 40 },
  // @ts-expect-error serde_json: missing field `price`
  { kind: "Bought" },
  { kind: "Sold", copper: 3 },
  // @ts-expect-error serde_json: invalid type: string "lots", expected u32
  { kind: "Sold", copper: "lots" },
  { kind: "Calmed" },
  { kind: "Changed", Clear: null },
  { kind: "Boosted", rate: 2 },
  // @ts-expect-error serde_json: missing field `rate`
  { kind: "Boosted" },
  // @ts-expect-error serde_json: missing field `rate`
  { kind: "Faded" },
  // @ts-expect-error serde_json: missing field `rate`
  { kind: "Stored" },
  { kind: "Surveyed", top: 2, bottom: 7 },
  // @ts-expect-error serde_json: missing field `top`
  { kind: "Surveyed", start: 2, end: 7 },
] satisfies $.generate.game.Event.Input[]);

// `Vein` as JSON.parse reads it from serde_json
void ([{ ore: "copper", depths: { top: 3, bottom: 9 } }] satisfies $.generate.game.Vein[]);

// `Vein` as serde_json reads it
void ([
  { ore: "tin", depths: { top: 1, bottom: 4 } },
  // @ts-expect-error serde_json: missing field `top` at line 1 column 41
  { ore: "tin", depths: { start: 1, end: 4 } },
] satisfies $.generate.game.Vein.Input[]);

// `Lull` as JSON.parse reads it from serde_json
void ([{}] satisfies $.generate.game.Lull[]);

// `Lull` as serde_json reads it
void ([
  // @ts-expect-error serde_json: invalid type: integer `5`, expected struct Lull at line 1 column 1
  5,
] satisfies $.generate.game.Lull.Input[]);

// `Trend` as JSON.parse reads it from serde_json
void ([{ change: -0.0 }, { change: null }] satisfies $.generate.game.Trend[]);
