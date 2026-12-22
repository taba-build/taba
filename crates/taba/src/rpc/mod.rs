//! Taba's RPC

mod error;
mod router;
mod session;
#[cfg(test)]
mod tests;
mod wire;

pub use self::{
    error::Error,
    router::{BuildError, Builder, Handler, Replies, Router, State},
    session::Session,
    wire::{Frame, Messages},
};

#[doc(hidden)]
pub mod __private {
    pub use super::wire::{Answer, Message, Rejection, SafeInteger};
}
