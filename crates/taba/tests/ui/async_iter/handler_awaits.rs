//! An async iterator's handler that awaits before returning its stream.

use futures_util::{Stream, stream};
use serde::Deserialize;
use taba::{AsyncIter, Input, Never, Procedure, Procedures, rpc::Router};

#[derive(Deserialize, Input)]
struct Ore;

impl Procedure for Ore {
    type Output = AsyncIter<u32>;
    type Error = Never;
}

async fn ore(_: Ore) -> impl Stream<Item = Result<u32, Never>> {
    stream::iter([Ok(3)])
}

fn main() {
    Router::builder([Procedures::new().declare::<Ore>()]).handle(ore);
}
