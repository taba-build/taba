//! Keeps a handler's panic from ending its session.

use alloc::{borrow::ToOwned, string::String};
use core::{any::Any, mem};
use std::panic::{AssertUnwindSafe, catch_unwind};

use futures_util::{
    FutureExt, Stream, StreamExt,
    stream::{self, BoxStream},
};

use super::wire::{Outcome, Rejection};

/// A stream that rejects if its handler panics.
pub(super) struct PanicSafeStream(BoxStream<'static, Outcome>);

impl PanicSafeStream {
    pub(super) fn new(stream: impl Stream<Item = Outcome> + Send + 'static) -> Self {
        Self(stream.boxed())
    }

    pub(super) async fn next(&mut self) -> Option<Outcome> {
        catch_panic(self.0.next()).await
    }
}

impl Drop for PanicSafeStream {
    fn drop(&mut self) {
        let stream = mem::replace(&mut self.0, stream::empty().boxed());

        // canceling an async iterator drops this on the session's own task
        let _ = catch_unwind(AssertUnwindSafe(|| drop(stream)));
    }
}

/// Awaits `future`, rejecting the request if it panics.
pub(super) async fn catch_panic<T: From<Outcome>>(future: impl Future<Output = T>) -> T {
    AssertUnwindSafe(future).catch_unwind().await.unwrap_or_else(|payload| {
        let message = panic_message(&*payload).to_owned();
        Outcome::Reject(Rejection::Panic(message)).into()
    })
}

/// Taken from `std::panicking::payload_as_str`.
fn panic_message(payload: &(dyn Any + Send)) -> &str {
    if let Some(message) = payload.downcast_ref::<&str>() {
        message
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message
    } else {
        "Box<dyn Any>"
    }
}

#[cfg(test)]
mod tests {
    use alloc::boxed::Box;
    use std::panic::catch_unwind;

    use futures_util::{StreamExt, stream};

    use super::PanicSafeStream;
    use crate::rpc::wire::Outcome;

    #[test]
    fn a_panic_on_drop_doesnt_end_the_session() {
        struct PanicsOnDrop;

        impl Drop for PanicsOnDrop {
            fn drop(&mut self) {
                panic!("the mine flooded")
            }
        }

        let stream = || stream::iter([PanicsOnDrop]).map(|_| Outcome::Ok(Box::default()));
        assert!(catch_unwind(|| drop(stream())).is_err());
        assert!(catch_unwind(|| drop(PanicSafeStream::new(stream()))).is_ok());
    }
}
