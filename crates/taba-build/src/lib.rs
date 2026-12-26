//! Taba's build tools
#![cfg_attr(docsrs, feature(doc_cfg))]

#[cfg(feature = "bundle")]
mod bundle;
#[cfg(feature = "typescript")]
mod typescript;

#[cfg(feature = "bundle")]
pub use self::bundle::{BundleError, bundle};
#[cfg(feature = "typescript")]
pub use self::typescript::client::{TypeScript, WriteError};

#[cfg(feature = "typescript")]
#[doc(hidden)]
pub mod __private {
    #[cfg(feature = "test")]
    pub use crate::typescript::cases::{Cases, RoundTrip};
    pub use crate::typescript::client::Client;
}
