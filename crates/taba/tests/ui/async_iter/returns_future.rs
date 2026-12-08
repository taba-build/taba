//! An async iterator's handler that returns a future.

use serde::Deserialize;
use taba::{AsyncIter, Input, Never, Procedure, Procedures, rpc::Router};

#[derive(Deserialize, Input)]
struct Ore;

impl Procedure for Ore {
    type Output = AsyncIter<u32>;
    type Error = Never;
}

async fn ore(_: Ore) -> Result<u32, Never> {
    Ok(3)
}

fn main() {
    Router::builder([Procedures::new().declare::<Ore>()]).handle(ore);
}
