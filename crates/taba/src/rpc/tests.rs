//! An idle game's procedures, for tests to reply to with handlers of their own.

use std::prelude::rust_2024::*;

use serde::{Deserialize, Serialize};

use crate::{AsyncIter, Input, Never, Output, Procedure};

#[derive(Clone)]
pub(super) struct Game {
    pub(super) drills: u32,
}

#[derive(Deserialize, Input)]
pub(super) struct Buy {
    pub(super) generator: Generator,
}

#[derive(Deserialize, Input)]
pub(super) enum Generator {
    Drill,
    Furnace,
}

#[derive(Serialize, Output)]
pub(super) enum BuyError {
    CantAfford { missing: u32 },
}

impl Procedure for Buy {
    type Output = u32;
    type Error = BuyError;
}

#[derive(Deserialize, Input)]
pub(super) struct Sell;

impl Procedure for Sell {
    type Output = u32;
    type Error = Never;
}

#[derive(Deserialize, Input)]
pub(super) struct Hire;

impl Procedure for Hire {
    type Output = u32;
    type Error = Never;
}

#[derive(Deserialize, Input)]
pub(super) struct Ore;

impl Procedure for Ore {
    type Output = AsyncIter<u32>;
    type Error = Never;
}
