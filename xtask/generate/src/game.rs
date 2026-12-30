//! An idle game's types, and what serde_json writes and reads for them.
#![expect(dead_code, reason = "the types exist for their shapes")]

use std::{collections::BTreeMap, marker::PhantomData, ops::Range};

use serde::{Deserialize, Serialize};
use serde_json::json;
use taba::{AsyncIter, Input, Never, Output, Procedure, Procedures};
use taba_build::{
    // WARNING: `__private` isn't public API, don't use it outside this repo
    __private::Cases,
    TypeScript,
};

/// A machine that makes ore.
#[derive(Serialize, Deserialize, Output, Input)]
#[serde(rename_all = "lowercase")]
enum Generator {
    Drill,
    Furnace,
}

/// The mine, after a tick.
///
/// Sent once per tick.
#[derive(Serialize, Output)]
struct Mine<'a> {
    /// Ore on hand, by kind.
    ore: BTreeMap<String, u32>,

    /// The last hauls, newest first.
    hauls: Vec<(Generator, f64)>,

    /// What the shop sells.
    for_sale: Vec<shop::Generator>,

    /// The level below, dug on a `*/5` schedule.
    deeper: Option<Box<Mine<'a>>>,

    running: bool,

    /// The last survey, as the surveyor wrote it.
    survey: serde_json::Value,

    #[serde(rename = "gift-note")]
    gift_note: &'a str,

    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    boost: Option<Boost>,

    #[serde(flatten)]
    weather: Weather,

    /// What's on its way.
    incoming: Vec<Shipment<shop::Generator>>,

    /// The generator that dug last.
    last_digger: Id<Generator>,

    /// Ore dug since the game began.
    #[taba(allow_precision_loss)]
    dug: u64,

    age: Age,
}

/// Ticks since the mine opened.
#[derive(Serialize, Output)]
#[taba(allow_precision_loss)]
struct Age(u64);

/// The weather over the mine.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
enum Weather {
    Clear,
    Storm { strength: u32 },
}

/// An id for one kind of thing.
#[derive(Serialize, Output)]
struct Id<T> {
    raw: u32,
    kind: PhantomData<T>,
}

/// Something a shipment can carry.
trait Freight {}

impl Freight for shop::Generator {}

/// A boost the mine is under.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Boost {
    /// How many times faster it digs.
    rate: u32,
}

/// Something on its way to the mine.
#[derive(Serialize, Deserialize, Output, Input)]
struct Shipment<T: Freight> {
    /// Ticks until it arrives.
    eta: u32,

    #[serde(flatten)]
    cargo: T,

    /// The shipment after it.
    next: Option<Box<Shipment<T>>>,
}

#[derive(Serialize, Output)]
enum Unreachable {}

mod shop {
    use serde::{Deserialize, Serialize};
    use taba::{AsyncIter, Input, Output, Procedure};

    /// A generator for sale.
    #[derive(Debug, Serialize, Deserialize, Output, Input)]
    pub(super) struct Generator {
        /// What it costs, in ore.
        pub(super) price: u32,
    }

    /// Sells a generator back, for some of its price.
    #[derive(Deserialize, Input)]
    pub(super) struct Sell(pub(super) Generator);

    impl Procedure for Sell {
        type Output = u32;
        type Error = String;
    }

    /// Each new price, until the shop closes.
    #[derive(Deserialize, Input)]
    pub(super) struct Prices;

    impl Procedure for Prices {
        type Output = AsyncIter<u32>;
        type Error = String;
    }
}

/// Buys generators.
#[derive(Deserialize, Input)]
#[serde(untagged)]
enum Buy {
    One(Generator),

    Batch {
        generator: Generator,

        /// How many beyond the first, none when absent.
        #[serde(default)]
        extra: u32,

        /// A note for the shop.
        note: serde_json::Value,
    },

    Delivered(Shipment<shop::Generator>),
}

impl Procedure for Buy {
    type Output = Cart;
    type Error = Never;
}

/// The mine after each tick.
#[derive(Deserialize, Input)]
struct Ticks;

impl Procedure for Ticks {
    type Output = AsyncIter<Mine<'static>>;
    type Error = Never;
}

/// Saves the game as text.
#[derive(Deserialize, Input)]
struct Export;

impl Procedure for Export {
    type Output = String;
    type Error = Never;
    const NAME: &str = "exportSave";
}

/// A cart of ore, by kind.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Cart {
    /// What pulls it.
    pulled_by: String,

    #[serde(flatten)]
    ore: BTreeMap<String, u32>,
}

/// A claim on a vein.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Claim {
    owner: String,

    /// Ore dug, by kind.
    #[serde(flatten)]
    dug: BTreeMap<String, u32>,

    /// What the owner noted, by kind.
    #[serde(flatten)]
    notes: BTreeMap<String, String>,
}

/// A train, and the wagon it pulls.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Train {
    engine: String,

    #[serde(flatten)]
    wagon: Wagon,
}

/// A wagon of ore, by kind.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Wagon {
    load: u32,

    #[serde(flatten)]
    ore: BTreeMap<String, u32>,
}

/// Ore piled up under a boost, by kind.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Stockpile {
    #[serde(flatten)]
    boost: Boost,

    #[serde(flatten)]
    ore: BTreeMap<String, u32>,
}

/// A hold, and its ore by kind once it has some.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Hold {
    owner: String,

    #[serde(flatten)]
    ore: Option<BTreeMap<String, u32>>,
}

/// Ore counted, by kind.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Inventory {
    #[serde(flatten)]
    ore: BTreeMap<String, u32>,
}

/// The surveyor's notes, by vein.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Notebook {
    author: String,

    #[serde(flatten)]
    notes: BTreeMap<String, serde_json::Value>,
}

/// A vein someone saw, and whatever they noted about it.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Sighting {
    ore: String,

    #[serde(flatten)]
    notes: serde_json::Value,
}

/// The next tick's forecast.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Forecast {
    tick: u32,

    #[serde(flatten)]
    calm: Calm,

    #[serde(flatten)]
    weather: Weather,

    #[serde(flatten)]
    boost: Option<Boost>,
}

/// No change in the weather.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Calm;

/// A pause between storms.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Lull {}

/// A parcel, whatever it holds.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Parcel<T> {
    weight: u32,

    #[serde(flatten)]
    contents: T,
}

/// Something that happened at the mine.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
#[serde(tag = "kind")]
enum Event {
    Bought(shop::Generator),
    Sold(BTreeMap<String, u32>),
    Calmed(Calm),
    Changed(Weather),
    Boosted(Option<Boost>),
    Faded(Spent),
    Stored(Reserve),
    Surveyed(#[serde(with = "Depths")] Range<u32>),
}

/// A boost that ran out.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Spent(Option<Boost>);

/// A boost kept for later.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
#[serde(transparent)]
struct Reserve(Option<Boost>);

/// A seam of ore, between two depths.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Vein {
    ore: String,

    #[serde(with = "Depths")]
    depths: Range<u32>,
}

/// A range of depths, from top to bottom.
#[derive(Serialize, Deserialize, Output, Input)]
#[serde(remote = "Range")]
struct Depths<Idx> {
    #[serde(rename = "top")]
    start: Idx,

    #[serde(rename = "bottom")]
    end: Idx,
}

/// How the dig rate moved over the last tick.
#[derive(Debug, Serialize, Deserialize, Output, Input)]
struct Trend {
    /// Ore per tick, below zero when it slowed.
    change: f64,
}

/// Ore by kind, whatever names the kind.
#[derive(Serialize, Output)]
struct Tally<K>(BTreeMap<K, u32>);

/// The game's procedures.
fn procedures() -> Procedures {
    Procedures::new()
        .declare::<Buy>()
        .declare::<Ticks>()
        .declare::<Export>()
        .declare::<shop::Sell>()
        .declare::<shop::Prices>()
}

/// The client `usage.ts` imports.
pub fn client() -> TypeScript {
    TypeScript::new()
        .package(procedures())
        .vitest()
        .output::<Mine>()
        .output::<Unreachable>()
        .input::<Buy>()
        .both::<Cart>()
        .both::<Claim>()
        .both::<Train>()
        .both::<Stockpile>()
        .both::<Hold>()
        .both::<Inventory>()
        .both::<Notebook>()
        .both::<Sighting>()
        .both::<Forecast>()
        .both::<Lull>()
        .both::<Parcel<Calm>>()
        .both::<Parcel<Weather>>()
        .both::<Parcel<Option<Boost>>>()
        .both::<Parcel<serde_json::Value>>()
        .both::<Event>()
        .both::<Vein>()
        .both::<Trend>()
        .output::<Tally<String>>()
}

/// The values in `cases.ts` and `round-trips.txt`.
pub fn cases() -> Cases {
    let deeper = Mine {
        ore: BTreeMap::new(),
        hauls: vec![],
        for_sale: vec![],
        deeper: None,
        running: false,
        survey: json!(null),
        gift_note: "",
        boost: None,
        weather: Weather::Clear,
        incoming: vec![],
        last_digger: Id { raw: 0, kind: PhantomData },
        dug: 0,
        age: Age(0),
    };
    let mut cases = Cases::new("./bindings/index.js");
    cases.output(&[Mine {
        ore: BTreeMap::from([("copper".to_owned(), 12)]),
        hauls: vec![(Generator::Drill, 1.5), (Generator::Furnace, f64::NAN)],
        for_sale: vec![shop::Generator { price: 40 }],
        deeper: Some(Box::new(deeper)),
        running: true,
        survey: json!({ "depth": 3, "veins": ["copper"] }),
        gift_note: "for the drill",
        boost: Some(Boost { rate: 2 }),
        weather: Weather::Storm { strength: 4 },
        incoming: vec![Shipment {
            eta: 2,
            cargo: shop::Generator { price: 40 },
            next: Some(Box::new(Shipment {
                eta: 5,
                cargo: shop::Generator { price: 60 },
                next: None,
            })),
        }],
        last_digger: Id { raw: 1, kind: PhantomData },
        dug: 1_200,
        age: Age(7),
    }]);
    cases.input::<Buy>(&[
        r#""drill""#,
        r#""shovel""#,
        r#"{"generator":"furnace","note":{"from":"the shop"}}"#,
        r#"{"generator":"furnace","extra":2,"note":null}"#,
        r#"{"generator":"furnace"}"#,
        r#"{"eta":3,"price":40,"next":{"eta":1,"price":60}}"#,
        r#"{"eta":3}"#,
    ]);

    cases.both(&[
        Cart { pulled_by: "mule".to_owned(), ore: ore([("copper", 3)]) },
        Cart { pulled_by: "mule".to_owned(), ore: ore([("pulled_by", 7)]) },
    ]);
    cases.input::<Cart>(&[
        r#"{"pulled_by":"mule","copper":3}"#,
        r#"{"pulled_by":7}"#,
        r#"{"pulled_by":"mule","copper":"lots"}"#,
    ]);

    let notes = BTreeMap::from([("copper".to_owned(), "rich".to_owned())]);
    cases.both(&[Claim { owner: "ana".to_owned(), dug: ore([("copper", 1)]), notes }]);
    cases.input::<Claim>(&[r#"{"owner":"ana"}"#, r#"{"owner":"ana","copper":1}"#]);

    let wagon = Wagon { load: 2, ore: ore([("engine", 5)]) };
    cases.both(&[Train { engine: "steam".to_owned(), wagon }]);
    cases.input::<Train>(&[
        r#"{"engine":"steam","load":2,"copper":3}"#,
        r#"{"engine":"steam","load":2,"copper":"x"}"#,
    ]);

    cases.both(&[Stockpile { boost: Boost { rate: 1 }, ore: ore([("copper", 2)]) }]);
    cases.input::<Stockpile>(&[r#"{"rate":1,"copper":2}"#, r#"{"copper":2}"#]);

    cases.both(&[
        Hold { owner: "ana".to_owned(), ore: None },
        Hold { owner: "ana".to_owned(), ore: Some(ore([("copper", 1)])) },
    ]);
    cases.input::<Hold>(&[r#"{"owner":"ana"}"#, r#"{"owner":"ana","copper":1}"#]);

    cases.both(&[Inventory { ore: ore([("copper", 3)]) }]);
    cases.input::<Inventory>(&[r#"{"copper":3}"#, r#"{"copper":"lots"}"#]);

    let notes = BTreeMap::from([("copper".to_owned(), json!("seen twice"))]);
    cases.both(&[Notebook { author: "ana".to_owned(), notes }]);
    cases.input::<Notebook>(&[r#"{"author":"ana","copper":"seen","tin":[1]}"#, r#"{"author":5}"#]);

    cases.both(&[
        Sighting { ore: "copper".to_owned(), notes: json!({ "depth": 3 }) },
        Sighting { ore: "copper".to_owned(), notes: json!(null) },
    ]);
    cases.input::<Sighting>(&[r#"{"ore":"tin","depth":3,"wet":true}"#, r#"{"ore":5,"depth":3}"#]);

    let storm = Weather::Storm { strength: 2 };
    cases.both(&[
        Forecast { tick: 1, calm: Calm, weather: Weather::Clear, boost: None },
        Forecast { tick: 1, calm: Calm, weather: storm, boost: Some(Boost { rate: 3 }) },
    ]);
    cases.input::<Forecast>(&[
        r#"{"tick":1,"Clear":null}"#,
        r#"{"tick":1,"Storm":{"strength":2},"rate":3}"#,
        r#"{"tick":1,"Clear":"Clear"}"#,
    ]);

    cases.both(&[Parcel { weight: 1, contents: Calm }]);
    cases.both(&[Parcel { weight: 1, contents: Weather::Clear }]);
    cases.both(&[
        Parcel { weight: 1, contents: None::<Boost> },
        Parcel { weight: 1, contents: Some(Boost { rate: 3 }) },
    ]);
    cases.both(&[Parcel { weight: 1, contents: json!({ "from": "ana" }) }]);
    cases.input::<Parcel<Calm>>(&[r#"{"weight":1}"#]);
    cases.input::<Parcel<Weather>>(&[r#"{"weight":1,"Clear":null}"#]);
    cases.input::<Parcel<Option<Boost>>>(&[r#"{"weight":1}"#]);
    cases.input::<Parcel<serde_json::Value>>(&[r#"{"weight":1,"from":"ana"}"#]);

    cases.both(&[
        Event::Bought(shop::Generator { price: 40 }),
        Event::Sold(ore([("copper", 3)])),
        Event::Sold(ore([("kind", 3)])),
        Event::Calmed(Calm),
        Event::Changed(Weather::Clear),
        Event::Surveyed(2..7),
    ]);
    cases.input::<Event>(&[
        r#"{"kind":"Bought","price":40}"#,
        r#"{"kind":"Bought"}"#,
        r#"{"kind":"Sold","copper":3}"#,
        r#"{"kind":"Sold","copper":"lots"}"#,
        r#"{"kind":"Calmed"}"#,
        r#"{"kind":"Changed","Clear":null}"#,
        r#"{"kind":"Boosted","rate":2}"#,
        r#"{"kind":"Boosted"}"#,
        r#"{"kind":"Faded"}"#,
        r#"{"kind":"Stored"}"#,
        r#"{"kind":"Surveyed","top":2,"bottom":7}"#,
        r#"{"kind":"Surveyed","start":2,"end":7}"#,
    ]);

    cases.both(&[Vein { ore: "copper".to_owned(), depths: 3..9 }]);
    cases.input::<Vein>(&[
        r#"{"ore":"tin","depths":{"top":1,"bottom":4}}"#,
        r#"{"ore":"tin","depths":{"start":1,"end":4}}"#,
    ]);

    cases.both(&[Lull {}]);
    cases.input::<Lull>(&["5"]);

    cases.both(&[Trend { change: -0.0 }, Trend { change: f64::NAN }]);
    cases
}

/// Ore by kind.
fn ore<const N: usize>(kinds: [(&str, u32); N]) -> BTreeMap<String, u32> {
    kinds.into_iter().map(|(kind, count)| (kind.to_owned(), count)).collect()
}
