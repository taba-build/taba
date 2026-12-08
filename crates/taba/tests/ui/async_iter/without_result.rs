//! An async iterator's handler that streams items without a `Result`.

use futures_util::{Stream, stream};
use serde::Deserialize;
use taba::{AsyncIter, Input, Never, Procedure, Procedures, rpc::Router};

#[derive(Deserialize, Input)]
struct Ore;

impl Procedure for Ore {
    type Output = AsyncIter<u32>;
    type Error = Never;
}

fn ore(_: Ore) -> impl Stream<Item = u32> {
    stream::iter([3])
}

fn main() {
    Router::builder([Procedures::new().declare::<Ore>()]).handle(ore);
}
