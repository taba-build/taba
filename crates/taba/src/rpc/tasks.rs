//! Runs requests in tasks, until they finish or get canceled.

use alloc::{boxed::Box, collections::BTreeMap};
use core::{fmt, future};

use futures_util::{FutureExt, Stream};
use serde_json::value::RawValue;
use tokio_util::task::JoinMap;

use super::{
    Error,
    panics::{PanicSafeStream, catch_panic},
    wire::{Answer, Outcome, Reply, SafeInteger, Step},
};

/// A session's open requests.
///
/// Dropping it aborts them all.
#[derive(Default)]
pub(super) struct Tasks {
    running: JoinMap<SafeInteger, TaskOutput>,

    /// A request leaves once it's done or canceled.
    open: BTreeMap<SafeInteger, OpenRequest>,
}

enum OpenRequest {
    Call,
    AsyncIter(StreamSlot),
}

/// An async iterator's stream, or `None` while a task is using it.
type StreamSlot = Option<PanicSafeStream>;

/// What a task returns.
enum TaskOutput {
    Call(Outcome),

    /// Gives the stream back, to get the next value from.
    Next {
        value: Box<RawValue>,
        stream: PanicSafeStream,
    },

    End(Option<Outcome>),
}

impl Tasks {
    /// Runs `call` until it has an outcome.
    pub(super) fn call(
        &mut self,
        id: SafeInteger,
        call: impl Future<Output = Outcome> + Send + 'static,
    ) {
        self.open.insert(id, OpenRequest::Call);
        self.running.spawn(id, catch_panic(call).map(TaskOutput::Call));
    }

    /// Keeps `stream` until there's a [`next`](Self::next).
    pub(super) fn async_iter(
        &mut self,
        id: SafeInteger,
        stream: impl Stream<Item = Outcome> + Send + 'static,
    ) {
        self.open.insert(id, OpenRequest::AsyncIter(Some(PanicSafeStream::new(stream))));
    }

    /// Asks an async iterator for its next value.
    ///
    /// # Errors
    ///
    /// It's still getting the last one.
    pub(super) fn next(&mut self, id: SafeInteger) -> Result<(), Error> {
        // canceled or ended
        let Some(OpenRequest::AsyncIter(slot)) = self.open.get_mut(&id) else { return Ok(()) };

        let mut stream = slot.take().ok_or_else(|| Error::second_next(id))?;
        let next = async move {
            // a stream faster than its reader would fill memory, so only poll when asked
            match stream.next().await {
                Some(Outcome::Ok(value)) => TaskOutput::Next { value, stream },
                last => TaskOutput::End(last),
            }
        };
        self.running.spawn(id, next);
        Ok(())
    }

    /// Stops a request that's no longer wanted.
    ///
    /// e.g. `controller.abort()` or a `break` out of `for await` in TypeScript.
    pub(super) fn cancel(&mut self, id: SafeInteger) {
        self.running.abort(&id);
        self.open.remove(&id);
    }

    /// Waits for a request to have an answer.
    pub(super) async fn answer(&mut self) -> Answer {
        while let Some((id, output)) = self.running.join_next().await {
            // a canceled task has nothing to return
            let Ok(output) = output else { continue };

            if let Some(reply) = self.reply(id, output) {
                return Answer { id, reply };
            }
        }

        // nothing to answer until TypeScript asks for something
        future::pending().await
    }

    /// Returns `None` for a request that was canceled after it finished.
    fn reply(&mut self, id: SafeInteger, output: TaskOutput) -> Option<Reply> {
        let step = match output {
            TaskOutput::Call(outcome) => {
                self.open.remove(&id)?;
                return Some(Reply::Call(outcome));
            }
            TaskOutput::Next { value, stream } => {
                let Some(OpenRequest::AsyncIter(slot)) = self.open.get_mut(&id) else {
                    return None;
                };

                *slot = Some(stream);
                Step::Next(value)
            }
            TaskOutput::End(last) => {
                self.open.remove(&id)?;
                Step::End(last)
            }
        };

        Some(Reply::AsyncIter(step))
    }
}

impl fmt::Debug for Tasks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tasks").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use alloc::boxed::Box;
    use core::future::ready;

    use futures_util::FutureExt;
    use tokio::{runtime::Handle, task::yield_now};

    use super::Tasks;
    use crate::rpc::wire::{Outcome, SafeInteger};

    #[tokio::test]
    async fn a_cancel_drops_a_finished_answer() {
        let [kept, canceled]: [SafeInteger; 2] = serde_json::from_str("[0, 1]").unwrap();
        let mut tasks = Tasks::default();
        tasks.call(kept, ready(Outcome::Ok(Box::default())));
        tasks.call(canceled, ready(Outcome::Ok(Box::default())));

        // let everything finish so we aren't testing canceling a running one
        while Handle::current().metrics().num_alive_tasks() > 0 {
            yield_now().await;
        }

        tasks.cancel(canceled);
        let mut answered = || tasks.answer().now_or_never().map(|answer| answer.id);
        assert_eq!(answered(), Some(kept));
        assert_eq!(answered(), None);
    }
}
