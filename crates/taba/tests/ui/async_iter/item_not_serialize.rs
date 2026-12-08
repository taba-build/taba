//! An async iterator of an item that isn't `Serialize`.

use futures_util::{Stream, stream};
use serde::Deserialize;
use taba::{AsyncIter, Input, Never, Procedure, Procedures, rpc::Router};

#[derive(Deserialize, Input)]
struct Ore;

struct Nugget;

impl Procedure for Ore {
    type Output = AsyncIter<Nugget>;
    type Error = Never;
}

fn ore(_: Ore) -> impl Stream<Item = Result<Nugget, Never>> {
    stream::iter([Ok(Nugget)])
}

fn main() {
    Router::builder([Procedures::new().declare::<Ore>()]).handle(ore);
}
