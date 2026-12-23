//! A session, as a transport drives it.

use alloc::{borrow::ToOwned, collections::BTreeMap, string::String, sync::Arc};
use core::{any::Any, panic::AssertUnwindSafe, pin::pin};

use futures_util::{FutureExt, Stream, StreamExt};
use tokio::{
    runtime::Handle,
    sync::{
        Semaphore,
        mpsc::{self, Receiver, Sender},
    },
};
use tokio_util::task::JoinMap;

use super::{
    Router,
    wire::{Answer, Header, Kind, Message, Messages, Outcome, Rejection, SafeInteger, Start},
};

/// One page's requests, answered by a [`Router`].
///
/// A transport starts one each time a page connects. Dropping it ends it, aborting every call and
/// async iterator still running.
#[derive(Debug)]
pub struct Session {
    router: Arc<Router>,
    runtime: Handle,

    /// Tasks post answers to it, and a poll takes them from `poll`.
    mailbox: Mailbox,

    /// How many `next`s each running async iterator hasn't answered yet.
    nexts: BTreeMap<SafeInteger, Arc<Semaphore>>,

    /// Held across a poll's wait, so a second poll waits its turn.
    poll: Arc<tokio::sync::Mutex<Receiver<Answer>>>,

    /// Dropping it aborts every call and async iterator still running.
    tasks: JoinMap<SafeInteger, ()>,
}

impl Session {
    /// A session whose handlers run on `runtime`.
    pub fn new(router: Arc<Router>, runtime: Handle) -> Self {
        // answers wait in their own tasks, where a cancel can still drop them
        let (mailbox, poll) = mpsc::channel(1);
        Self {
            router,
            runtime,
            mailbox: Mailbox(mailbox),
            nexts: BTreeMap::new(),
            poll: Arc::new(tokio::sync::Mutex::new(poll)),
            tasks: JoinMap::new(),
        }
    }

    /// Applies each message, in the order sent.
    pub fn send(&mut self, Messages(messages): Messages) {
        self.remove_finished();
        for message in messages {
            self.apply(message);
        }
    }

    /// The next answer, once there is one, or `None` once the session ends.
    pub fn poll(&self) -> impl Future<Output = Option<Answer>> + Send + use<> {
        let poll = Arc::clone(&self.poll);
        async move { poll.lock().await.recv().await }
    }

    fn remove_finished(&mut self) {
        while let Some((id, _)) = self.tasks.try_join_next() {
            self.nexts.remove(&id);
        }
    }

    /// Starts, pulls or cancels one request.
    fn apply(&mut self, message: Message<Start>) {
        match message {
            Message::Start(start) => self.start(start),
            Message::Next(id) => {
                if let Some(nexts) = self.nexts.get(&id) {
                    nexts.add_permits(1);
                }
            }
            Message::Cancel(id) => {
                self.tasks.abort(&id);
                self.nexts.remove(&id);
            }
        }
    }

    fn start(&mut self, Start { header, request }: Start) {
        let Header { id, kind, procedure } = header;
        let router = Arc::clone(&self.router);
        let mailbox = self.mailbox.clone();
        match kind {
            Kind::Call => {
                let task = async move {
                    let outcome = guarded(router.call(&procedure, request)).await;
                    mailbox.post(Answer::Call(id, outcome)).await;
                };
                self.tasks.spawn_on(id, task, &self.runtime);
            }
            Kind::AsyncIter => {
                // handler lazily starts at first `next`
                let outcomes =
                    async move { router.async_iter(&procedure, request) }.flatten_stream();

                let nexts = Arc::new(Semaphore::new(0));
                let task = mailbox.deliver(id, outcomes, Arc::clone(&nexts));
                self.tasks.spawn_on(id, task, &self.runtime);
                self.nexts.insert(id, nexts);
            }
        }
    }
}

/// Where a session's tasks post their answers.
#[derive(Clone, Debug)]
struct Mailbox(Sender<Answer>);

impl Mailbox {
    /// Waits for room, then posts `answer`.
    async fn post(&self, answer: Answer) {
        // send fails only once the session ends and drops the receiver
        let _ = self.0.send(answer).await;
    }

    /// Answers each `next` with the async iterator's next outcome, until one isn't a value.
    async fn deliver(
        self,
        id: SafeInteger,
        outcomes: impl Stream<Item = Outcome>,
        nexts: Arc<Semaphore>,
    ) {
        let mut outcomes = pin!(outcomes);
        while let Ok(owed) = nexts.acquire().await {
            owed.forget();

            let outcome = guarded(outcomes.next()).await;
            let is_last = !matches!(outcome, Some(Outcome::Value(_)));
            self.post(Answer::Next(id, outcome)).await;
            if is_last {
                return;
            }
        }
    }
}

/// Awaits `outcome`, rejecting the request if the app's code panics.
async fn guarded<T: From<Outcome>>(outcome: impl Future<Output = T>) -> T {
    AssertUnwindSafe(outcome).catch_unwind().await.unwrap_or_else(|payload| {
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
    use core::{future::ready, time::Duration};

    use futures_util::stream::{self, Empty};
    use serde_json::{Value, json};
    use tokio::{
        runtime::{Builder, Runtime},
        time::timeout,
    };

    use super::Session;
    use crate::{
        Never, Procedures,
        rpc::{
            Messages, Router,
            tests::{Buy, Ore},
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
        insta::assert_snapshot!(backend.poll(), @r#"{"kind":"Call","value":[42,{"kind":"Value","value":3}]}"#);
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
        {"kind":"Call","value":[1,{"kind":"Value","value":10}]}
        {"kind":"Next","value":[0,{"kind":"Value","value":3}]}
        {"kind":"Call","value":[2,{"kind":"Value","value":10}]}
        {"kind":"Next","value":[0,{"kind":"Value","value":6}]}
        {"kind":"Next","value":[0,null]}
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
        {"kind":"Next","value":[0,{"kind":"Value","value":3}]}
        {"kind":"Next","value":[0,{"kind":"Value","value":6}]}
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
        {"kind":"Call","value":[1,{"kind":"Value","value":10}]}
        {"kind":"Next","value":[0,{"kind":"Reject","value":{"kind":"Panic","value":"the mine flooded"}}]}
        "#);
    }

    #[test]
    fn a_cancel_stops_its_async_iter() {
        let ore = |_: Ore| stream::iter([Ok(3), Ok(6)]);
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let batch = json!([
            { "kind": "Start", "value": { "id": 0, "kind": "AsyncIter", "procedure": "taba::rpc::tests::Ore" } }, null,
            { "kind": "Cancel", "value": 0 },
            { "kind": "Next", "value": 0 },
            { "kind": "Start", "value": { "id": 1, "kind": "Call", "procedure": "taba::rpc::tests::Buy" } }, { "generator": "Drill" },
        ]);
        backend.send(batch);
        insta::assert_snapshot!(backend.poll(), @r#"{"kind":"Call","value":[1,{"kind":"Value","value":10}]}"#);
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
        {"kind":"Next","value":[0,{"kind":"Reject","value":{"kind":"Panic","value":"the mine flooded at depth 3"}}]}
        {"kind":"Call","value":[1,{"kind":"Value","value":10}]}
        "#);
    }

    #[test]
    fn a_waiting_poll_ends_with_its_session() {
        let Backend { runtime, session } = Backend::new(Router::builder([]).build().unwrap());
        let poll = session.poll();
        drop(session);
        assert!(runtime.block_on(poll).is_none());
    }
}
