//! Runs each request in its own task, until it finishes or gets canceled.

use alloc::collections::BTreeMap;

use tokio::{
    runtime::Handle,
    sync::mpsc::{self, UnboundedReceiver, UnboundedSender},
};
use tokio_util::task::JoinMap;

use super::wire::SafeInteger;

/// A task for each running request.
///
/// Dropping it aborts them all.
#[derive(Debug)]
pub(super) struct Tasks {
    runtime: Handle,
    tasks: JoinMap<SafeInteger, ()>,

    /// Sends each async iterator its `next`s, to answer in turn.
    nexts: BTreeMap<SafeInteger, UnboundedSender<()>>,
}

impl Tasks {
    pub(super) fn new(runtime: Handle) -> Self {
        Self { runtime, tasks: JoinMap::new(), nexts: BTreeMap::new() }
    }

    /// Runs `task`, aborting any task already under `id`.
    pub(super) fn spawn(
        &mut self,
        id: SafeInteger,
        task: impl Future<Output = ()> + Send + 'static,
    ) {
        // forget finished/canceled tasks
        while let Some((id, _)) = self.tasks.try_join_next() {
            drop(self.nexts.remove(&id));
        }

        self.tasks.spawn_on(id, task, &self.runtime);
    }

    /// Runs `task`, sending it each [`next`](Self::next).
    pub(super) fn spawn_async_iter<F>(
        &mut self,
        id: SafeInteger,
        task: impl FnOnce(UnboundedReceiver<()>) -> F,
    ) where
        F: Future<Output = ()> + Send + 'static,
    {
        let (sender, nexts) = mpsc::unbounded_channel();
        self.spawn(id, task(nexts));
        self.nexts.insert(id, sender);
    }

    /// Asks an async iterator for its next value.
    pub(super) fn next(&self, id: SafeInteger) {
        if let Some(sender) = self.nexts.get(&id) {
            // ignore the error, nobody is waiting if its task ended
            let _ = sender.send(());
        }
    }

    /// Stops a request that's no longer wanted.
    ///
    /// e.g. `controller.abort()` or a `break` out of `for await` in TypeScript.
    pub(super) fn cancel(&mut self, id: SafeInteger) {
        self.tasks.abort(&id);
    }
}
