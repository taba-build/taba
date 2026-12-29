//! A session, as a transport drives it.

use alloc::sync::Arc;

use futures_util::{FutureExt, future::lazy};
use tokio::sync::{
    Mutex as TokioMutex,
    mpsc::{self, Receiver, Sender, UnboundedReceiver, UnboundedSender},
};

use super::{
    Error, Router,
    tasks::Tasks,
    wire::{Answer, Ask, Message, Messages, SafeInteger, Start},
};

/// One page's requests, answered by a [`Router`].
///
/// A transport starts one each time a page connects. Dropping it ends it, aborting every call and
/// async iterator still running.
#[derive(Debug)]
pub struct Session {
    messages: UnboundedSender<Messages>,

    /// Held across a poll's wait, so a second poll waits its turn.
    answers: Arc<TokioMutex<Receiver<Result<Answer, Error>>>>,
}

impl Session {
    /// Creates a session and the future that runs it.
    ///
    /// Spawn the future on tokio, nothing gets answered until then.
    pub fn new(router: Arc<Router>) -> (Self, impl Future<Output = ()> + Send + use<>) {
        // uses more memory if messages pile up, but `send` never waits for room
        let (messages, receiver) = mpsc::unbounded_channel();

        // one at a time, so a cancel can still drop the rest
        let (sender, answers) = mpsc::channel(1);

        let session = Self { messages, answers: Arc::new(TokioMutex::new(answers)) };
        let session_loop = SessionLoop { router, tasks: Tasks::default(), answers: sender };
        (session, session_loop.run(receiver))
    }

    /// Applies each message, in the order sent.
    ///
    /// # Errors
    ///
    /// The session ended.
    pub fn send(&self, messages: Messages) -> Result<(), Error> {
        self.messages.send(messages).map_err(|_| Error::ended())
    }

    /// Waits for the next answer.
    ///
    /// # Errors
    ///
    /// The session ended.
    pub fn poll(&self) -> impl Future<Output = Result<Answer, Error>> + Send + use<> {
        let answers = Arc::clone(&self.answers);
        async move { answers.lock().await.recv().await.unwrap_or_else(|| Err(Error::ended())) }
    }
}

/// Owns everything a session is running.
struct SessionLoop {
    router: Arc<Router>,
    tasks: Tasks,
    answers: Sender<Result<Answer, Error>>,
}

impl SessionLoop {
    /// Runs until the [`Session`] is dropped or has to end.
    async fn run(mut self, mut messages: UnboundedReceiver<Messages>) {
        while let Ok(()) = self.step(&mut messages).await {}
    }

    /// Handles whatever comes next.
    ///
    /// # Errors
    ///
    /// The session ended.
    async fn step(&mut self, messages: &mut UnboundedReceiver<Messages>) -> Result<(), Error> {
        tokio::select! {
            biased; // TypeScript might be canceling something that's about to answer

            messages = messages.recv() => {
                if let Err(error) = self.apply(messages.ok_or_else(Error::ended)?) {
                    self.answers.send(Err(error)).await.map_err(|_| Error::ended())?;
                    return Err(Error::ended());
                }
            }

            answered = answer(&self.answers, &mut self.tasks) => answered?,
        }

        Ok(())
    }

    fn apply(&mut self, Messages(messages): Messages) -> Result<(), Error> {
        for Message { id, ask } in messages {
            match ask {
                Ask::Call(start) => self.call(id, start),
                Ask::AsyncIter(start) => self.async_iter(id, start),
                Ask::Next => self.tasks.next(id)?,
                Ask::Cancel => self.tasks.cancel(id),
            }
        }

        Ok(())
    }

    fn call(&mut self, id: SafeInteger, Start { procedure, request }: Start) {
        let router = Arc::clone(&self.router);

        // the task has to own everything it uses
        self.tasks.call(id, async move { router.call(&procedure, request).await });
    }

    fn async_iter(&mut self, id: SafeInteger, Start { procedure, request }: Start) {
        let router = Arc::clone(&self.router);

        // lazy so the handler starts in its own task
        let stream = lazy(move |_| router.async_iter(&procedure, request));
        self.tasks.async_iter(id, stream.flatten_stream());
    }
}

/// Answers the next request to finish.
async fn answer(answers: &Sender<Result<Answer, Error>>, tasks: &mut Tasks) -> Result<(), Error> {
    // wait for room first, a finished request can still be canceled until then
    let room = answers.reserve().await.map_err(|_| Error::ended())?;
    room.send(Ok(tasks.answer().await));
    Ok(())
}

#[cfg(test)]
mod tests {
    use alloc::{
        string::{String, ToString},
        vec::Vec,
    };
    use core::{
        future::{Ready, pending, ready},
        time::Duration,
    };

    use futures_util::stream::{self, Empty};
    use serde_json::{Value, json};
    use tokio::{
        runtime::{Builder, Runtime},
        task::yield_now,
        time::{sleep, timeout},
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
            let (session, running) = Session::new(router.into());
            runtime.spawn(running);
            Self { runtime, session }
        }

        /// Sends each value on its own line.
        fn send(&mut self, lines: Value) {
            let lines: Vec<_> = lines.as_array().unwrap().iter().map(Value::to_string).collect();
            self.session.send(Messages::parse(lines.join("\n").as_bytes()).unwrap()).unwrap();
        }

        /// The next answer as JSON, or why there's none.
        ///
        /// The runtime's clock is [paused](tokio::time::pause), so the timeout fires only when
        /// no task can post an answer.
        fn poll(&self) -> String {
            let poll = self.session.poll();
            let poll = async { timeout(Duration::from_secs(1), poll).await };
            match self.runtime.block_on(poll) {
                Ok(Ok(answer)) => serde_json::to_string(&answer).unwrap(),
                Ok(Err(error)) => error.to_string(),
                Err(_) => "no answer is coming".to_string(),
            }
        }
    }

    #[test]
    fn a_call_answers_under_its_id() {
        let buy = |_: Buy| ready(Ok(3));
        let builder = Router::builder([Procedures::new().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(buy).build().unwrap());
        let call = json!([{ "id": 42, "ask": { "kind": "Call", "value": "taba::rpc::tests::Buy" } }, { "generator": "Drill" }]);
        backend.send(call);
        insta::assert_snapshot!(backend.poll(), @r#"{"id":42,"reply":{"kind":"Call","value":{"kind":"Ok","value":3}}}"#);
    }

    #[test]
    fn an_async_iter_waits_for_each_next_until_it_ends() {
        let ore = |_: Ore| stream::iter([Ok(3), Ok(6)]);
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let batches = [
            json!([
                { "id": 0, "ask": { "kind": "AsyncIter", "value": "taba::rpc::tests::Ore" } }, null,
                { "id": 1, "ask": { "kind": "Call", "value": "taba::rpc::tests::Buy" } }, { "generator": "Drill" },
            ]),
            json!([
                { "id": 0, "ask": { "kind": "Next" } },
                { "id": 2, "ask": { "kind": "Call", "value": "taba::rpc::tests::Buy" } }, { "generator": "Drill" },
            ]),
            json!([]),
            json!([{ "id": 0, "ask": { "kind": "Next" } }]),
            json!([{ "id": 0, "ask": { "kind": "Next" } }]),
        ];
        let answers = batches.map(|batch| {
            backend.send(batch);
            backend.poll()
        });
        insta::assert_snapshot!(answers.join("\n"), @r#"
        {"id":1,"reply":{"kind":"Call","value":{"kind":"Ok","value":10}}}
        {"id":0,"reply":{"kind":"AsyncIter","value":{"kind":"Next","value":3}}}
        {"id":2,"reply":{"kind":"Call","value":{"kind":"Ok","value":10}}}
        {"id":0,"reply":{"kind":"AsyncIter","value":{"kind":"Next","value":6}}}
        {"id":0,"reply":{"kind":"AsyncIter","value":{"kind":"End","value":null}}}
        "#);
    }

    /// We'd rather fail loudly on a bug than leave TypeScript waiting forever.
    #[test]
    fn a_second_next_before_an_answer_ends_the_session() {
        let ore = |_: Ore| stream::iter([Ok(3), Ok(6)]);
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let batch = json!([
            { "id": 0, "ask": { "kind": "AsyncIter", "value": "taba::rpc::tests::Ore" } }, null,
            { "id": 0, "ask": { "kind": "Next" } },
            { "id": 0, "ask": { "kind": "Next" } },
            { "id": 1, "ask": { "kind": "Call", "value": "taba::rpc::tests::Buy" } }, { "generator": "Drill" },
        ]);
        backend.send(batch);
        let answers = [backend.poll(), backend.poll()];
        insta::assert_snapshot!(answers.join("\n"), @r"
        async iterator 0 got another `Next` before answering the last one
        this session has ended
        ");
    }

    #[test]
    fn an_async_iter_starts_at_its_first_next() {
        let ore = |_: Ore| -> Empty<Result<u32, Never>> { panic!("the mine flooded") };
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let batches = [
            json!([
                { "id": 0, "ask": { "kind": "AsyncIter", "value": "taba::rpc::tests::Ore" } }, null,
                { "id": 1, "ask": { "kind": "Call", "value": "taba::rpc::tests::Buy" } }, { "generator": "Drill" },
            ]),
            json!([{ "id": 0, "ask": { "kind": "Next" } }]),
        ];
        let answers = batches.map(|batch| {
            backend.send(batch);
            backend.poll()
        });
        insta::assert_snapshot!(answers.join("\n"), @r#"
        {"id":1,"reply":{"kind":"Call","value":{"kind":"Ok","value":10}}}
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
            { "id": 0, "ask": { "kind": "AsyncIter", "value": "taba::rpc::tests::Ore" } }, null,
            { "id": 1, "ask": { "kind": "Call", "value": "taba::rpc::tests::Buy" } }, { "generator": "Drill" },
            { "id": 0, "ask": { "kind": "Cancel" } },
            { "id": 0, "ask": { "kind": "Next" } },
        ]);
        backend.send(batch);
        insta::assert_snapshot!(backend.poll(), @r#"{"id":1,"reply":{"kind":"Call","value":{"kind":"Ok","value":10}}}"#);
    }

    #[test]
    fn a_cancel_drops_a_finished_answer() {
        let buy = |_: Buy| ready(Ok(10));
        let builder = Router::builder([Procedures::new().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(buy).build().unwrap());
        let batch = json!([
            { "id": 0, "ask": { "kind": "Call", "value": "taba::rpc::tests::Buy" } }, { "generator": "Drill" },
            { "id": 1, "ask": { "kind": "Call", "value": "taba::rpc::tests::Buy" } }, { "generator": "Drill" },
        ]);
        backend.send(batch);

        // let both calls finish before anyone polls
        backend.runtime.block_on(async { sleep(Duration::from_secs(1)).await });
        backend.send(json!([{ "id": 1, "ask": { "kind": "Cancel" } }]));

        let answers = [backend.poll(), backend.poll()];
        insta::assert_snapshot!(answers.join("\n"), @r#"
        {"id":0,"reply":{"kind":"Call","value":{"kind":"Ok","value":10}}}
        no answer is coming
        "#);
    }

    #[test]
    fn a_panic_rejects_its_request() {
        let depth = 3;
        let ore = move |_: Ore| -> Empty<Result<u32, Never>> {
            panic!("the mine flooded at depth {depth}")
        };
        let buy = |_: Buy| -> Ready<Result<u32, BuyError>> { panic!("the drill broke") };
        let builder = Router::builder([Procedures::new().declare::<Ore>().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(ore).handle(buy).build().unwrap());
        let batches = [
            json!([
                { "id": 0, "ask": { "kind": "AsyncIter", "value": "taba::rpc::tests::Ore" } }, null,
                { "id": 0, "ask": { "kind": "Next" } },
            ]),
            json!([{ "id": 1, "ask": { "kind": "Call", "value": "taba::rpc::tests::Buy" } }, { "generator": "Drill" }]),
        ];
        let answers = batches.map(|batch| {
            backend.send(batch);
            backend.poll()
        });
        insta::assert_snapshot!(answers.join("\n"), @r#"
        {"id":0,"reply":{"kind":"AsyncIter","value":{"kind":"End","value":{"kind":"Reject","value":{"kind":"Panic","value":"the mine flooded at depth 3"}}}}}
        {"id":1,"reply":{"kind":"Call","value":{"kind":"Reject","value":{"kind":"Panic","value":"the drill broke"}}}}
        "#);
    }

    #[test]
    fn a_running_call_ends_with_its_session() {
        let buy = |_: Buy| pending::<Result<u32, BuyError>>();
        let builder = Router::builder([Procedures::new().declare::<Buy>()]);
        let mut backend = Backend::new(builder.handle(buy).build().unwrap());
        let call = json!([{ "id": 0, "ask": { "kind": "Call", "value": "taba::rpc::tests::Buy" } }, { "generator": "Drill" }]);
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
        insta::assert_snapshot!(runtime.block_on(poll).unwrap_err(), @"this session has ended");
    }
}
