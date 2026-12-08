//! Sessions, as a backend reaches them.

use alloc::{borrow::ToOwned, collections::BTreeMap, string::String, sync::Arc};
use core::{any::Any, panic::AssertUnwindSafe, pin::pin};
use std::sync::{Mutex, MutexGuard};

use futures_util::{FutureExt, Stream, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::{
    runtime::Handle,
    sync::{
        Semaphore,
        mpsc::{self, Receiver, Sender},
    },
};
use tokio_util::task::JoinMap;

use super::{
    Error, Router,
    wire::{Answer, Batch, Frame, Message, Rejection, SafeInteger},
};
use crate::{Input, Output};

/// A session's id.
#[derive(
    Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Output, Input,
)]
pub struct SessionId(SafeInteger);

/// Sessions, each at an address, answered by one [`Router`].
///
/// A backend hands it each connect, send and poll, and decides when an address's sessions end.
///
/// Session ids count up to JavaScript's <code>2<sup>53</sup> - 1</code> (9 quadrillion). After
/// that many connects, ids stop changing, and each new session replaces the last. At a million
/// connects a second, that's about 285 years.
#[derive(Debug)]
pub struct Sessions {
    inner: Mutex<Inner>,
    router: Arc<Router>,
    runtime: Handle,
}

impl Sessions {
    /// Sessions whose handlers run on `runtime`.
    pub fn new(router: Router, runtime: Handle) -> Self {
        Self { inner: Mutex::default(), router: Arc::new(router), runtime }
    }

    /// Starts a session at `address`.
    pub fn connect(&self, address: impl Into<String>) -> SessionId {
        let address = address.into();
        self.lock().connect(address)
    }

    /// Applies a batch of messages, in the order sent.
    ///
    /// # Errors
    ///
    /// The session has ended, or `body` is malformed for send.
    pub fn send(&self, address: &str, body: &[u8]) -> Result<(), Error> {
        let Batch(id, messages) = serde_json::from_slice(body).map_err(Error::malformed)?;
        let mut inner = self.lock();
        let session = inner.get(address, id)?;
        session.reap();
        for message in messages {
            session.apply(&self.router, &self.runtime, message);
        }
        Ok(())
    }

    /// The session's next frame, once there is one.
    ///
    /// # Errors
    ///
    /// The session has ended, or `body` isn't a poll.
    pub fn poll(
        &self,
        address: &str,
        body: &[u8],
    ) -> impl Future<Output = Result<Frame, Error>> + Send + use<> {
        let poll = serde_json::from_slice(body).map_err(Error::malformed).and_then(|id| {
            let mut inner = self.lock();
            let session = inner.get(address, id)?;
            Ok(Arc::clone(&session.poll))
        });

        async move { poll?.lock().await.recv().await.ok_or_else(Error::ended) }
    }

    /// Ends every session at `address`, aborting their calls and async iterators.
    pub fn end(&self, address: &str) {
        self.lock().end(address);
    }

    /// This lock is internal to taba, handlers run code in their own tasks.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }
}

/// Sessions by id.
#[derive(Debug, Default)]
struct Inner {
    by_id: BTreeMap<SessionId, Session>,

    /// The id the next connect gets.
    next: SafeInteger,
}

impl Inner {
    /// Starts a session at `address`.
    fn connect(&mut self, address: String) -> SessionId {
        let id = SessionId(self.next);
        self.next = self.next.saturating_next();
        self.by_id.insert(id, Session::new(address));
        id
    }

    /// The session `id` names at `address`, or [`Error::ended`].
    ///
    /// This prevents a request from being able to look at other sessions.
    fn get(&mut self, address: &str, id: SessionId) -> Result<&mut Session, Error> {
        let session = self.by_id.get_mut(&id).filter(|session| session.address == address);
        session.ok_or_else(Error::ended)
    }

    fn end(&mut self, address: &str) {
        self.by_id.retain(|_, session| session.address != address);
    }
}

/// What one session owns.
///
/// Its own mailbox gives an old session's frames no route to a new one.
#[derive(Debug)]
struct Session {
    /// The only address whose requests reach it.
    address: String,

    /// Tasks post frames to it, and a poll takes them from `poll`.
    mailbox: Mailbox,

    /// How many `next`s each running async iterator hasn't answered yet.
    nexts: BTreeMap<SafeInteger, Arc<Semaphore>>,

    /// Held across a poll's wait, so a second poll waits its turn.
    poll: Arc<tokio::sync::Mutex<Receiver<Frame>>>,

    /// Dropping it aborts every call and async iterator still running.
    tasks: JoinMap<SafeInteger, ()>,
}

impl Session {
    /// A session at `address`.
    ///
    /// Its mailbox holds one frame, so a task posting waits until a poll takes the last one.
    fn new(address: String) -> Self {
        let (mailbox, poll) = mpsc::channel(1);
        let mailbox = Mailbox(mailbox);
        let poll = Arc::new(tokio::sync::Mutex::new(poll));
        Self { address, mailbox, poll, tasks: JoinMap::new(), nexts: BTreeMap::new() }
    }

    /// Forgets each finished task and its `next`s.
    fn reap(&mut self) {
        while let Some((id, _)) = self.tasks.try_join_next() {
            self.nexts.remove(&id);
        }
    }

    /// Starts, pulls or cancels one request.
    fn apply(&mut self, router: &Arc<Router>, runtime: &Handle, message: Message) {
        match message {
            Message::Call(id, name, request) => {
                let router = Arc::clone(router);
                let mailbox = self.mailbox.clone();
                let task = async move {
                    let answer = guarded(router.call(&name, &request)).await;
                    mailbox.post(Frame::Call(id, answer)).await;
                };
                self.tasks.spawn_on(id, task, runtime);
            }
            Message::AsyncIter(id, name, request) => {
                let router = Arc::clone(router);

                // handler lazily starts at first `next`
                let answers = async move { router.async_iter(&name, &request) }.flatten_stream();

                let nexts = Arc::new(Semaphore::new(0));
                let task = self.mailbox.clone().deliver(id, answers, Arc::clone(&nexts));
                self.tasks.spawn_on(id, task, runtime);
                self.nexts.insert(id, nexts);
            }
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
}

/// Where a session's tasks post their frames.
#[derive(Clone, Debug)]
struct Mailbox(Sender<Frame>);

impl Mailbox {
    /// Waits for room, then posts `frame`.
    async fn post(&self, frame: Frame) {
        // send fails only once the session ends and drops the receiver
        let _ = self.0.send(frame).await;
    }

    /// Answers each `next` with the async iterator's next answer, until one isn't a value.
    async fn deliver(
        self,
        id: SafeInteger,
        answers: impl Stream<Item = Answer>,
        nexts: Arc<Semaphore>,
    ) {
        let mut answers = pin!(answers);
        while let Ok(owed) = nexts.acquire().await {
            owed.forget();

            let answer = guarded(answers.next()).await;
            let is_last = !matches!(answer, Some(Answer::Value(_)));
            self.post(Frame::Next(id, answer)).await;
            if is_last {
                return;
            }
        }
    }
}

/// Awaits `answer`, rejecting the request if the app's code panics.
async fn guarded<T: From<Answer>>(answer: impl Future<Output = T>) -> T {
    AssertUnwindSafe(answer).catch_unwind().await.unwrap_or_else(|payload| {
        let message = panic_message(&*payload).to_owned();
        Answer::Reject(Rejection::Panic(message)).into()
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
    use alloc::string::{String, ToString};
    use core::{future::ready, time::Duration};

    use futures_util::stream::{self, Empty};
    use serde_json::{Value, json};
    use tokio::{
        runtime::{Builder, Runtime},
        time::timeout,
    };

    use super::{SessionId, Sessions};
    use crate::{
        Never, Procedures,
        rpc::{
            Error, Router,
            tests::{Buy, Ore},
        },
    };

    /// A test backend over [`Sessions`], on a runtime the test drives.
    struct Backend {
        runtime: Runtime,
        sessions: Sessions,
    }

    impl Backend {
        fn new(router: Router) -> Self {
            let runtime =
                Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
            let sessions = Sessions::new(router, runtime.handle().clone());
            Self { runtime, sessions }
        }

        /// Sends `batch` as `id`'s session at `address`.
        fn send(&self, address: &str, id: SessionId, batch: Value) -> Result<(), Error> {
            self.sessions.send(address, &serde_json::to_vec(&json!([id, batch])).unwrap())
        }

        /// The next frame for `id`'s session at `address` as JSON, or why there's none.
        ///
        /// The runtime's clock is [paused](tokio::time::pause), so the timeout fires only when
        /// no task can post a frame.
        fn poll(&self, address: &str, id: SessionId) -> String {
            let poll = self.sessions.poll(address, &serde_json::to_vec(&id).unwrap());
            let poll = async { timeout(Duration::from_secs(1), poll).await };
            match self.runtime.block_on(poll) {
                Ok(Ok(frame)) => serde_json::to_string(&frame).unwrap(),
                Ok(Err(error)) => error.to_string(),
                Err(_) => "no frame is coming".to_string(),
            }
        }
    }

    #[test]
    fn a_call_answers_under_its_id() {
        let buy = |_: Buy| ready(Ok(3));
        let builder = Router::builder([Procedures::new().declare::<Buy>()]);
        let backend = Backend::new(builder.handle(buy).build().unwrap());
        let id = backend.sessions.connect("main");
        let call = json!([{ "kind": "Call", "value": [42, "taba::rpc::tests::Buy", { "generator": "Drill" }] }]);
        backend.send("main", id, call).unwrap();
        insta::assert_snapshot!(backend.poll("main", id), @r#"{"kind":"Call","value":[42,{"kind":"Value","value":3}]}"#);
    }

    #[test]
    fn an_async_iter_waits_for_each_next_until_it_ends() {
        let ore = |_: Ore| stream::iter([Ok(3), Ok(6)]);
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let id = backend.sessions.connect("main");
        let batches = [
            json!([
                { "kind": "AsyncIter", "value": [0, "taba::rpc::tests::Ore", null] },
                { "kind": "Call", "value": [1, "taba::rpc::tests::Buy", { "generator": "Drill" }] },
            ]),
            json!([
                { "kind": "Next", "value": 0 },
                { "kind": "Call", "value": [2, "taba::rpc::tests::Buy", { "generator": "Drill" }] },
            ]),
            json!([]),
            json!([{ "kind": "Next", "value": 0 }]),
            json!([{ "kind": "Next", "value": 0 }]),
        ];
        let frames = batches.map(|batch| {
            backend.send("main", id, batch).unwrap();
            backend.poll("main", id)
        });
        insta::assert_snapshot!(frames.join("\n"), @r#"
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
        let backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let id = backend.sessions.connect("main");
        let batch = json!([
            { "kind": "AsyncIter", "value": [0, "taba::rpc::tests::Ore", null] },
            { "kind": "Next", "value": 0 },
            { "kind": "Next", "value": 0 },
            { "kind": "Call", "value": [1, "taba::rpc::tests::Buy", { "generator": "Drill" }] },
        ]);
        backend.send("main", id, batch).unwrap();
        let frames = [backend.poll("main", id), backend.poll("main", id)];
        insta::assert_snapshot!(frames.join("\n"), @r#"
        {"kind":"Next","value":[0,{"kind":"Value","value":3}]}
        {"kind":"Next","value":[0,{"kind":"Value","value":6}]}
        "#);
    }

    #[test]
    fn an_async_iter_starts_at_its_first_next() {
        let ore = |_: Ore| -> Empty<Result<u32, Never>> { panic!("the mine flooded") };
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let id = backend.sessions.connect("main");
        let batches = [
            json!([
                { "kind": "AsyncIter", "value": [0, "taba::rpc::tests::Ore", null] },
                { "kind": "Call", "value": [1, "taba::rpc::tests::Buy", { "generator": "Drill" }] },
            ]),
            json!([{ "kind": "Next", "value": 0 }]),
        ];
        let frames = batches.map(|batch| {
            backend.send("main", id, batch).unwrap();
            backend.poll("main", id)
        });
        insta::assert_snapshot!(frames.join("\n"), @r#"
        {"kind":"Call","value":[1,{"kind":"Value","value":10}]}
        {"kind":"Next","value":[0,{"kind":"Reject","value":{"kind":"Panic","value":"the mine flooded"}}]}
        "#);
    }

    #[test]
    fn a_cancel_stops_its_async_iter() {
        let ore = |_: Ore| stream::iter([Ok(3), Ok(6)]);
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let id = backend.sessions.connect("main");
        let batch = json!([
            { "kind": "AsyncIter", "value": [0, "taba::rpc::tests::Ore", null] },
            { "kind": "Cancel", "value": 0 },
            { "kind": "Next", "value": 0 },
            { "kind": "Call", "value": [1, "taba::rpc::tests::Buy", { "generator": "Drill" }] },
        ]);
        backend.send("main", id, batch).unwrap();
        insta::assert_snapshot!(backend.poll("main", id), @r#"{"kind":"Call","value":[1,{"kind":"Value","value":10}]}"#);
    }

    #[test]
    fn a_panic_rejects_only_its_request() {
        let depth = 3;
        let ore = move |_: Ore| -> Empty<Result<u32, Never>> {
            panic!("the mine flooded at depth {depth}")
        };
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let id = backend.sessions.connect("main");
        let batches = [
            json!([
                { "kind": "AsyncIter", "value": [0, "taba::rpc::tests::Ore", null] },
                { "kind": "Next", "value": 0 },
            ]),
            json!([{ "kind": "Call", "value": [1, "taba::rpc::tests::Buy", { "generator": "Drill" }] }]),
        ];
        let frames = batches.map(|batch| {
            backend.send("main", id, batch).unwrap();
            backend.poll("main", id)
        });
        insta::assert_snapshot!(frames.join("\n"), @r#"
        {"kind":"Next","value":[0,{"kind":"Reject","value":{"kind":"Panic","value":"the mine flooded at depth 3"}}]}
        {"kind":"Call","value":[1,{"kind":"Value","value":10}]}
        "#);
    }

    #[test]
    fn an_ended_session_refuses_its_requests() {
        let backend = Backend::new(Router::builder([]).build().unwrap());
        let old = backend.sessions.connect("main");
        let held = backend.sessions.poll("main", &serde_json::to_vec(&old).unwrap());
        backend.sessions.end("main");
        backend.sessions.connect("main");
        let refused = [
            backend.send("main", old, json!([])).unwrap_err().to_string(),
            backend.runtime.block_on(held).unwrap_err().to_string(),
            backend.poll("main", old),
        ];
        insta::assert_snapshot!(refused.join("\n"), @"
        this session has ended
        this session has ended
        this session has ended
        ");
    }

    #[test]
    fn a_session_answers_only_its_address() {
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Buy>()]);
        let backend = Backend::new(builder.handle(buy).build().unwrap());
        let id = backend.sessions.connect("main");
        let call = json!([{ "kind": "Call", "value": [0, "taba::rpc::tests::Buy", { "generator": "Drill" }] }]);
        let elsewhere = backend.send("other", id, call.clone()).unwrap_err().to_string();
        backend.send("main", id, call).unwrap();
        let answered = backend.poll("main", id);
        insta::assert_snapshot!([elsewhere, answered].join("\n"), @r#"
        this session has ended
        {"kind":"Call","value":[0,{"kind":"Value","value":10}]}
        "#);
    }

    #[test]
    fn a_malformed_body_says_why() {
        let backend = Backend::new(Router::builder([]).build().unwrap());
        let error = backend.sessions.send("main", br#"{"session":0,"batch":[]}"#).unwrap_err();
        insta::assert_snapshot!(error, @"can't read what was sent: invalid type: map, expected tuple struct Batch at line 1 column 0");
    }
}
