//! A session, as a transport drives it.

use alloc::{borrow::ToOwned, string::String, sync::Arc};
use core::{any::Any, panic::AssertUnwindSafe};

use futures_util::{FutureExt, StreamExt, future::lazy};
use tokio::{
    runtime::Handle,
    sync::{
        Mutex as TokioMutex,
        mpsc::{self, Receiver, Sender},
    },
};

use super::{
    Router,
    tasks::Tasks,
    wire::{Answer, Header, Kind, Message, Messages, Outcome, Rejection, Reply, Start, Step},
};

/// One page's requests, answered by a [`Router`].
///
/// A transport starts one each time a page connects. Dropping it ends it, aborting every call and
/// async iterator still running.
#[derive(Debug)]
pub struct Session {
    router: Arc<Router>,
    tasks: Tasks,
    sender: Sender<Answer>,

    /// Held across a poll's wait, so a second poll waits its turn.
    receiver: Arc<TokioMutex<Receiver<Answer>>>,
}

impl Session {
    /// A session whose handlers run on `runtime`.
    pub fn new(router: Arc<Router>, runtime: Handle) -> Self {
        // one at a time, so a cancel can still drop the rest
        let (sender, receiver) = mpsc::channel(1);
        let receiver = Arc::new(TokioMutex::new(receiver));
        Self { router, tasks: Tasks::new(runtime), sender, receiver }
    }

    /// Applies each message, in the order sent.
    pub fn send(&mut self, Messages(messages): Messages) {
        for message in messages {
            match message {
                Message::Start(start) => self.start(start),
                Message::Next(id) => self.tasks.next(id),
                Message::Cancel(id) => self.tasks.cancel(id),
            }
        }
    }

    /// Waits for the next answer, returning `None` once the session ends.
    pub fn poll(&self) -> impl Future<Output = Option<Answer>> + Send + use<> {
        let receiver = Arc::clone(&self.receiver);
        async move { receiver.lock().await.recv().await }
    }

    fn start(&mut self, Start { header, request }: Start) {
        let Header { id, kind, procedure } = header;
        let router = Arc::clone(&self.router);
        let sender = self.sender.clone();
        match kind {
            Kind::Call => self.tasks.spawn(id, async move {
                let outcome = catch_panic(router.call(&procedure, request)).await;
                // ignore the error, nobody is waiting if the session ended
                let _ = sender.send(Answer { id, reply: Reply::Call(outcome) }).await;
            }),
            Kind::AsyncIter => self.tasks.spawn_async_iter(id, |mut nexts| async move {
                // lazy so `catch_panic` covers the handler too
                let mut outcomes =
                    lazy(|_| router.async_iter(&procedure, request)).flatten_stream();

                // answer each `Message::Next` until an outcome isn't a value
                while let Some(()) = nexts.recv().await {
                    let step = match catch_panic(outcomes.next()).await {
                        Some(Outcome::Value(value)) => Step::Next(value),
                        last => Step::End(last),
                    };
                    let is_last = matches!(step, Step::End(_));
                    let _ = sender.send(Answer { id, reply: Reply::AsyncIter(step) }).await;
                    if is_last {
                        break;
                    }
                }
            }),
        }
    }
}

/// Awaits `future`, rejecting the request if it panics.
async fn catch_panic<T: From<Outcome>>(future: impl Future<Output = T>) -> T {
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
    use alloc::{
        string::{String, ToString},
        vec::Vec,
    };
    use core::{
        future::{pending, ready},
        time::Duration,
    };

    use futures_util::stream::{self, Empty};
    use serde_json::{Value, json};
    use tokio::{
        runtime::{Builder, Runtime},
        task::yield_now,
        time::timeout,
    };

    use super::Session;
    use crate::{
        Never, Procedures,
        rpc::{
            Messages, Router,
            tests::{Buy, BuyError, Ore},
        },
    };

    /// A [`Session`] on a runtime the test drives.
    struct Backend {
        runtime: Runtime,
        session: Session,
    }

    impl Backend {
        fn new(router: Router) -> Self {
            let runtime =
                Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
            let session = Session::new(router.into(), runtime.handle().clone());
            Self { runtime, session }
        }

        /// Sends each value on its own line.
        fn send(&mut self, lines: Value) {
            let lines: Vec<_> = lines.as_array().unwrap().iter().map(Value::to_string).collect();
            self.session.send(Messages::parse(lines.join("\n").as_bytes()).unwrap());
        }

        /// The next answer as JSON, or why there's none.
        ///
        /// The runtime's clock is [paused](tokio::time::pause), so the timeout fires only when
        /// no task can post an answer.
        fn poll(&self) -> String {
            let poll = self.session.poll();
            let poll = async { timeout(Duration::from_secs(1), poll).await };
            match self.runtime.block_on(poll) {
                Ok(answer) => serde_json::to_string(&answer).unwrap(),
                Err(_) => "no answer is coming".to_string(),
            }
        }
    }

    #[test]
    fn a_call_answers_under_its_id() {
        let buy = |_: Buy| ready(Ok(3));
        let builder = Router::builder([Procedures::new().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(buy).build().unwrap());
        let call = json!([{ "kind": "Start", "value": { "id": 42, "kind": "Call", "procedure": "taba::rpc::tests::Buy" } }, { "generator": "Drill" }]);
        backend.send(call);
        insta::assert_snapshot!(backend.poll(), @r#"{"id":42,"reply":{"kind":"Call","value":{"kind":"Value","value":3}}}"#);
    }

    #[test]
    fn an_async_iter_waits_for_each_next_until_it_ends() {
        let ore = |_: Ore| stream::iter([Ok(3), Ok(6)]);
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let batches = [
            json!([
                { "kind": "Start", "value": { "id": 0, "kind": "AsyncIter", "procedure": "taba::rpc::tests::Ore" } }, null,
                { "kind": "Start", "value": { "id": 1, "kind": "Call", "procedure": "taba::rpc::tests::Buy" } }, { "generator": "Drill" },
            ]),
            json!([
                { "kind": "Next", "value": 0 },
                { "kind": "Start", "value": { "id": 2, "kind": "Call", "procedure": "taba::rpc::tests::Buy" } }, { "generator": "Drill" },
            ]),
            json!([]),
            json!([{ "kind": "Next", "value": 0 }]),
            json!([{ "kind": "Next", "value": 0 }]),
        ];
        let answers = batches.map(|batch| {
            backend.send(batch);
            backend.poll()
        });
        insta::assert_snapshot!(answers.join("\n"), @r#"
        {"id":1,"reply":{"kind":"Call","value":{"kind":"Value","value":10}}}
        {"id":0,"reply":{"kind":"AsyncIter","value":{"kind":"Next","value":3}}}
        {"id":2,"reply":{"kind":"Call","value":{"kind":"Value","value":10}}}
        {"id":0,"reply":{"kind":"AsyncIter","value":{"kind":"Next","value":6}}}
        {"id":0,"reply":{"kind":"AsyncIter","value":{"kind":"End","value":null}}}
        "#);
    }

    #[test]
    fn an_async_iter_answers_every_next() {
        let ore = |_: Ore| stream::iter([Ok(3), Ok(6)]);
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let batch = json!([
            { "kind": "Start", "value": { "id": 0, "kind": "AsyncIter", "procedure": "taba::rpc::tests::Ore" } }, null,
            { "kind": "Next", "value": 0 },
            { "kind": "Next", "value": 0 },
            { "kind": "Start", "value": { "id": 1, "kind": "Call", "procedure": "taba::rpc::tests::Buy" } }, { "generator": "Drill" },
        ]);
        backend.send(batch);
        let answers = [backend.poll(), backend.poll()];
        insta::assert_snapshot!(answers.join("\n"), @r#"
        {"id":0,"reply":{"kind":"AsyncIter","value":{"kind":"Next","value":3}}}
        {"id":0,"reply":{"kind":"AsyncIter","value":{"kind":"Next","value":6}}}
        "#);
    }

    #[test]
    fn an_async_iter_starts_at_its_first_next() {
        let ore = |_: Ore| -> Empty<Result<u32, Never>> { panic!("the mine flooded") };
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let batches = [
            json!([
                { "kind": "Start", "value": { "id": 0, "kind": "AsyncIter", "procedure": "taba::rpc::tests::Ore" } }, null,
                { "kind": "Start", "value": { "id": 1, "kind": "Call", "procedure": "taba::rpc::tests::Buy" } }, { "generator": "Drill" },
            ]),
            json!([{ "kind": "Next", "value": 0 }]),
        ];
        let answers = batches.map(|batch| {
            backend.send(batch);
            backend.poll()
        });
        insta::assert_snapshot!(answers.join("\n"), @r#"
        {"id":1,"reply":{"kind":"Call","value":{"kind":"Value","value":10}}}
        {"id":0,"reply":{"kind":"AsyncIter","value":{"kind":"End","value":{"kind":"Reject","value":{"kind":"Panic","value":"the mine flooded"}}}}}
        "#);
    }

    #[test]
    fn a_cancel_stops_only_its_async_iter() {
        let ore = |_: Ore| stream::iter([Ok(3), Ok(6)]);
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let batch = json!([
            { "kind": "Start", "value": { "id": 0, "kind": "AsyncIter", "procedure": "taba::rpc::tests::Ore" } }, null,
            { "kind": "Start", "value": { "id": 1, "kind": "Call", "procedure": "taba::rpc::tests::Buy" } }, { "generator": "Drill" },
            { "kind": "Cancel", "value": 0 },
            { "kind": "Next", "value": 0 },
        ]);
        backend.send(batch);
        insta::assert_snapshot!(backend.poll(), @r#"{"id":1,"reply":{"kind":"Call","value":{"kind":"Value","value":10}}}"#);
    }

    #[test]
    fn a_panic_rejects_only_its_request() {
        let depth = 3;
        let ore = move |_: Ore| -> Empty<Result<u32, Never>> {
            panic!("the mine flooded at depth {depth}")
        };
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let batches = [
            json!([
                { "kind": "Start", "value": { "id": 0, "kind": "AsyncIter", "procedure": "taba::rpc::tests::Ore" } }, null,
                { "kind": "Next", "value": 0 },
            ]),
            json!([{ "kind": "Start", "value": { "id": 1, "kind": "Call", "procedure": "taba::rpc::tests::Buy" } }, { "generator": "Drill" }]),
        ];
        let answers = batches.map(|batch| {
            backend.send(batch);
            backend.poll()
        });
        insta::assert_snapshot!(answers.join("\n"), @r#"
        {"id":0,"reply":{"kind":"AsyncIter","value":{"kind":"End","value":{"kind":"Reject","value":{"kind":"Panic","value":"the mine flooded at depth 3"}}}}}
        {"id":1,"reply":{"kind":"Call","value":{"kind":"Value","value":10}}}
        "#);
    }

    #[test]
    fn a_running_call_ends_with_its_session() {
        let buy = |_: Buy| pending::<Result<u32, BuyError>>();
        let builder = Router::builder([Procedures::new().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(buy).build().unwrap());
        let call = json!([{ "kind": "Start", "value": { "id": 0, "kind": "Call", "procedure": "taba::rpc::tests::Buy" } }, { "generator": "Drill" }]);
        backend.send(call);
        insta::assert_snapshot!(backend.poll(), @"no answer is coming");

        let Backend { runtime, session } = backend;
        drop(session);
        runtime.block_on(yield_now());
        assert_eq!(runtime.metrics().num_alive_tasks(), 0);
    }

    #[test]
    fn a_waiting_poll_ends_with_its_session() {
        let Backend { runtime, session } = Backend::new(Router::builder([]).build().unwrap());
        let poll = session.poll();
        drop(session);
        assert!(runtime.block_on(poll).is_none());
    }
}
