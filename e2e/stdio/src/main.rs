//! Runs a Taba session over stdin and stdout, for our TypeScript tests.

use std::{future::pending, process, sync::Arc};

use futures_util::{Stream, StreamExt, stream};
use serde_json::Value;
use stdio::{
    Echo, EchoIter, Exit, Fail, Hang, HangIter, Panic, PanicIter, WaitForDrop, WaitForStart,
    procedures,
};
use taba::{
    Never,
    rpc::{Messages, Router, Session, State},
};
use tokio::{
    io::{AsyncBufReadExt, BufReader, stdin},
    sync::Notify,
};

#[derive(Default)]
struct Signals {
    started: Notify,
    dropped: Notify,
}

struct NotifyOnDrop(Arc<Signals>);

impl Drop for NotifyOnDrop {
    fn drop(&mut self) {
        self.0.dropped.notify_one();
    }
}

async fn never<T>(_guard: NotifyOnDrop) -> T {
    pending().await
}

async fn echo(Echo(value): Echo) -> Result<Value, Never> {
    Ok(value)
}

async fn fail(Fail(error): Fail) -> Result<Value, Value> {
    Err(error)
}

fn echo_iter(EchoIter { values, error }: EchoIter) -> impl Stream<Item = Result<Value, Value>> {
    stream::iter(values).map(Ok).chain(stream::iter([Err(error)]))
}

async fn hang(State(signals): State<Arc<Signals>>, _: Hang) -> Result<(), Never> {
    signals.started.notify_one();
    never(NotifyOnDrop(signals)).await
}

fn hang_iter(
    State(signals): State<Arc<Signals>>,
    _: HangIter,
) -> impl Stream<Item = Result<(), Never>> {
    stream::iter([Ok(())]).chain(stream::once(never(NotifyOnDrop(signals))))
}

async fn wait_for_start(State(signals): State<Arc<Signals>>, _: WaitForStart) -> Result<(), Never> {
    signals.started.notified().await;
    Ok(())
}

async fn wait_for_drop(State(signals): State<Arc<Signals>>, _: WaitForDrop) -> Result<(), Never> {
    signals.dropped.notified().await;
    Ok(())
}

async fn exit(_: Exit) -> Result<(), Never> {
    process::exit(0)
}

async fn panic(Panic(message): Panic) -> Result<(), Never> {
    panic!("{message}")
}

fn panic_iter(PanicIter(message): PanicIter) -> stream::Empty<Result<(), Never>> {
    panic!("{message}")
}

fn router() -> Router {
    Router::builder([procedures()])
        .with_state(Arc::<Signals>::default())
        .handle(echo)
        .handle(fail)
        .handle(echo_iter)
        .handle(hang)
        .handle(hang_iter)
        .handle(wait_for_start)
        .handle(wait_for_drop)
        .handle(exit)
        .handle(panic)
        .handle(panic_iter)
        .build()
        .unwrap()
}

#[tokio::main]
async fn main() {
    let (session, running) = Session::new(router().into());
    let session = Arc::new(session);
    tokio::spawn(running);

    let session_ = Arc::clone(&session);
    tokio::spawn(async move {
        while let Ok(answer) = session_.poll().await {
            println!("{}", serde_json::to_string(&answer).unwrap());
        }
    });

    // simple over robust, a panic here just fails the test
    let mut lines = BufReader::new(stdin()).lines();
    while let Some(line) = lines.next_line().await.unwrap() {
        let body: String = serde_json::from_str(&line).unwrap();
        session.send(Messages::parse(body.as_bytes()).unwrap()).unwrap();
    }
}
