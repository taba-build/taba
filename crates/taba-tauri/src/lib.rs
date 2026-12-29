//! Taba's Tauri transport
#![cfg_attr(docsrs, feature(doc_cfg))]

use std::{
    borrow::Cow,
    collections::BTreeMap,
    fmt,
    sync::{Arc, Mutex, MutexGuard},
};

use serde_core::Deserialize as _;
use taba::rpc::{Answer, Messages, Router, Session};
use tauri::{
    App, Builder, Context, Runtime, WindowEvent,
    async_runtime::{self, TokioHandle},
    ipc::{Invoke, InvokeBody, InvokeError, InvokeMessage},
};

/// A [`tauri::Builder`] answering Taba, wrapped to protect the invoke handler.
///
/// This overwrites any previous `invoke_handler`, so all previous commands reject as not found.
/// If you want those commands handled, pass them to [`WithTaba::with_fallback`] instead.
///
/// Making one takes Tauri's async runtime, so an app that sets its own with
/// [`tauri::async_runtime::set`] has to do so first.
pub struct WithTaba<R: Runtime>(Builder<R>);

impl<R: Runtime> WithTaba<R> {
    /// Answers only Taba commands, with `router`.
    pub fn new(builder: Builder<R>, router: Router) -> Self {
        Self::with_fallback(builder, router, |_| false)
    }

    /// Answers Taba commands with `router`, otherwise passing through to `fallback`.
    pub fn with_fallback<F>(builder: Builder<R>, router: Router, fallback: F) -> Self
    where
        F: Fn(Invoke<R>) -> bool + Send + Sync + 'static,
    {
        let runtime = async_runtime::handle().inner().clone();
        let sessions = Arc::new(Sessions::new(router, runtime));
        let destroyed = Arc::clone(&sessions);
        let builder = builder
            .on_window_event(move |window, event| {
                if let WindowEvent::Destroyed = event {
                    destroyed.end(window.label());
                }
            })
            .invoke_handler(handler(sessions, fallback));
        Self(builder)
    }

    /// [`tauri::Builder::run`].
    ///
    /// # Errors
    ///
    /// The app failed to build or run.
    pub fn run(self, context: Context<R>) -> tauri::Result<()> {
        self.0.run(context)
    }

    /// [`tauri::Builder::build`].
    ///
    /// # Errors
    ///
    /// The app failed to build.
    pub fn build(self, context: Context<R>) -> tauri::Result<App<R>> {
        self.0.build(context)
    }
}

impl<R: Runtime> fmt::Debug for WithTaba<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WithTaba").finish_non_exhaustive()
    }
}

/// Helpers for [`WithTaba`].
pub trait BuilderExt<R: Runtime> {
    /// [`WithTaba::new`].
    fn taba(self, router: Router) -> WithTaba<R>;

    /// [`WithTaba::with_fallback`].
    fn taba_with_fallback<F>(self, router: Router, fallback: F) -> WithTaba<R>
    where
        F: Fn(Invoke<R>) -> bool + Send + Sync + 'static;
}

impl<R: Runtime> BuilderExt<R> for Builder<R> {
    fn taba(self, router: Router) -> WithTaba<R> {
        WithTaba::new(self, router)
    }

    fn taba_with_fallback<F>(self, router: Router, fallback: F) -> WithTaba<R>
    where
        F: Fn(Invoke<R>) -> bool + Send + Sync + 'static,
    {
        WithTaba::with_fallback(self, router, fallback)
    }
}

/// Answers Taba commands from `sessions`.
fn handler<R: Runtime, F>(sessions: Arc<Sessions>, fallback: F) -> impl Fn(Invoke<R>) -> bool
where
    F: Fn(Invoke<R>) -> bool,
{
    move |invoke| {
        let message = &invoke.message;
        match message.command() {
            "taba::connect" => {
                invoke.resolver.resolve(sessions.connect(message.webview_ref().label()));
            }
            "taba::send" => {
                let sent = bytes(message.payload())
                    .and_then(|body| Messages::parse(&body).map_err(InvokeError::from_error))
                    .and_then(|messages| sessions.send(message, messages));
                invoke.resolver.respond(sent);
            }
            "taba::poll" => invoke.resolver.respond_async(sessions.poll(message)),
            _ => return fallback(invoke),
        }
        true
    }
}

/// Each webview's session.
///
/// Labels get reused when a page reloads or a closed window opens again. Every connect starts a
/// new session with its own id. A late command from the old page still has the old id, and is
/// refused. This is not a security mechanism.
struct Sessions {
    inner: Mutex<Inner>,
    router: Arc<Router>,
    runtime: TokioHandle,
}

impl Sessions {
    fn new(router: Router, runtime: TokioHandle) -> Self {
        Self { inner: Mutex::default(), router: Arc::new(router), runtime }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().expect("handlers run in their own tasks")
    }

    fn connect(&self, label: &str) -> String {
        let session = Session::new(Arc::clone(&self.router), self.runtime.clone());
        self.lock().connect(label, session)
    }

    fn send<R: Runtime>(
        &self,
        message: &InvokeMessage<R>,
        messages: Messages,
    ) -> Result<(), InvokeError> {
        self.lock().get(message)?.send(messages);
        Ok(())
    }

    fn poll<R: Runtime>(
        &self,
        message: &InvokeMessage<R>,
    ) -> impl Future<Output = Result<Answer, InvokeError>> + Send + use<R> {
        let poll = self.lock().get(message).map(|session| session.poll());
        async move { poll?.await.ok_or_else(ended) }
    }

    fn end(&self, label: &str) {
        self.lock().by_label.remove(label);
    }
}

struct Connection {
    id: String,
    session: Session,
}

#[derive(Default)]
struct Inner {
    by_label: BTreeMap<String, Connection>,

    /// The id the next connect gets.
    next: u64,
}

impl Inner {
    fn connect(&mut self, label: &str, session: Session) -> String {
        let id = self.next.to_string();
        self.next += 1;
        self.by_label.insert(label.to_owned(), Connection { id: id.clone(), session });
        id
    }

    /// The session `message` is for, unless it has ended.
    fn get<R: Runtime>(&mut self, message: &InvokeMessage<R>) -> Result<&mut Session, InvokeError> {
        let header = message.headers().get("Taba-Session");
        let header = header.ok_or_else(|| InvokeError::from("no `Taba-Session` header"))?;
        match self.by_label.get_mut(message.webview_ref().label()) {
            Some(Connection { id, session }) if header == id.as_str() => Ok(session),
            _ => Err(ended()),
        }
    }
}

fn ended() -> InvokeError {
    InvokeError::from("this session has ended")
}

/// A `Uint8Array` body's bytes.
///
/// It arrives raw, or as a JSON array of numbers when Tauri falls back to `postMessage`.
fn bytes(body: &InvokeBody) -> Result<Cow<'_, [u8]>, InvokeError> {
    match body {
        InvokeBody::Raw(bytes) => Ok(Cow::Borrowed(bytes)),
        InvokeBody::Json(numbers) => {
            Vec::<u8>::deserialize(numbers).map(Cow::Owned).map_err(InvokeError::from_error)
        }
    }
}

#[cfg(test)]
mod tests {
    use taba::rpc::Router;
    use tauri::{
        App, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
        http::HeaderMap,
        ipc::{CallbackFn, Invoke, InvokeBody, InvokeResponseBody},
        test::{
            INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder, mock_context, noop_assets,
        },
        webview::InvokeRequest,
    };

    use super::{BuilderExt, WithTaba};

    /// A Tauri app on Tauri's mock runtime.
    struct Mock(App<MockRuntime>);

    impl Mock {
        fn new(with_taba: WithTaba<MockRuntime>) -> Self {
            Self(with_taba.build(mock_context(noop_assets())).unwrap())
        }

        fn webview(&self, label: &str) -> Webview {
            let builder = WebviewWindowBuilder::new(&self.0, label, WebviewUrl::default());
            Webview(builder.build().unwrap())
        }
    }

    /// One webview of a [`Mock`].
    struct Webview(WebviewWindow<MockRuntime>);

    impl Webview {
        /// Invokes `command` from the webview's URL, which Tauri treats as local.
        fn invoke(&self, command: &str, headers: HeaderMap, body: InvokeBody) -> String {
            let request = InvokeRequest {
                cmd: command.to_owned(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: self.0.url().unwrap(),
                body,
                headers,
                invoke_key: INVOKE_KEY.to_owned(),
            };
            match get_ipc_response(&self.0, request) {
                Ok(InvokeResponseBody::Json(json)) => json,
                Ok(InvokeResponseBody::Raw(raw)) => String::from_utf8(raw).unwrap(),
                Err(error) => format!("rejected: {error}"),
            }
        }

        fn connect(&self) -> String {
            let id = self.invoke("taba::connect", HeaderMap::new(), InvokeBody::default());
            serde_json::from_str(&id).unwrap()
        }

        /// Sends `body` as `id`'s session.
        fn send(&self, id: &str, body: InvokeBody) -> String {
            let mut headers = HeaderMap::new();
            headers.insert("Taba-Session", id.parse().unwrap());
            self.invoke("taba::send", headers, body)
        }
    }

    fn no_messages() -> InvokeBody {
        InvokeBody::Raw(Vec::new())
    }

    fn router() -> Router {
        Router::builder([]).build().unwrap()
    }

    #[test]
    fn a_second_connect_ends_the_first() {
        let mock = Mock::new(mock_builder().taba(router()));
        let main = mock.webview("main");
        let first = main.connect();
        let second = main.connect();
        let sends = [first, second].map(|id| main.send(&id, no_messages()));
        insta::assert_snapshot!(sends.join("\n"), @r#"
        rejected: "this session has ended"
        null
        "#);
    }

    #[test]
    fn each_webview_has_its_own_sessions() {
        let mock = Mock::new(mock_builder().taba(router()));
        let main = mock.webview("main");
        let second = mock.webview("second");
        let id = main.connect();
        second.connect();
        let sends = [main.send(&id, no_messages()), second.send(&id, no_messages())];
        insta::assert_snapshot!(sends.join("\n"), @r#"
        null
        rejected: "this session has ended"
        "#);
    }

    #[test]
    fn a_json_body_reads_as_bytes() {
        let mock = Mock::new(mock_builder().taba(router()));
        let main = mock.webview("main");
        let id = main.connect();
        let next = br#"{"id":0,"ask":{"kind":"Next"}}"#;
        insta::assert_snapshot!(main.send(&id, InvokeBody::Json(next.as_slice().into())), @"null");
    }

    #[test]
    fn other_commands_reach_the_fallback() {
        let greet = |invoke: Invoke<MockRuntime>| match invoke.message.command() {
            "greet" => {
                invoke.resolver.resolve("hello");
                true
            }
            _ => false,
        };
        let mock = Mock::new(mock_builder().taba_with_fallback(router(), greet));
        let main = mock.webview("main");
        let answers = [
            main.invoke("greet", HeaderMap::new(), InvokeBody::default()),
            main.invoke("taba::connect", HeaderMap::new(), InvokeBody::default()),
        ];
        insta::assert_snapshot!(answers.join("\n"), @r#"
        "hello"
        "0"
        "#);
    }
}
