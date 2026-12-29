//! Taba's RPC

mod error;
mod panics;
mod router;
mod session;
mod tasks;
#[cfg(test)]
mod tests;
mod wire;

pub use self::{
    error::Error,
    router::{BuildError, Builder, Handler, Replies, Router, State},
    session::Session,
    wire::{Answer, Messages},
};

#[doc(hidden)]
pub mod __private {
    pub use super::wire::{Message, Outcome, Rejection, SafeInteger};
}
