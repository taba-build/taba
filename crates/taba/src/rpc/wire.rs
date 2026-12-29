//! Rust <-> TypeScript.
//!
//! TypeScript does all the asking. It sends [`Message`]s and polls for the [`Answer`]s. Rust never
//! sends anything on its own, which keeps transports simple.
//!
//! Async iterators work the same way. We don't touch a handler's stream until a [`Message::Next`]
//! comes in. A slow reader can take its time instead of getting flooded.

use alloc::{
    borrow::ToOwned,
    boxed::Box,
    string::{String, ToString},
    vec::Vec,
};

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, DeserializeOwned},
};
use serde_json::value::RawValue;

use super::Error;
use crate::{Input, Output, typescript::Shape};

/// A [Safe JavaScript Number](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Number/isSafeInteger#description) <code>2<sup>53</sup> – 1</code>.
///
/// Never above <code>[Number.MAX_SAFE_INTEGER](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Number/MAX_SAFE_INTEGER) 2<sup>53</sup> – 1</code>.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SafeInteger(u64);

impl SafeInteger {
    /// <code>[Number.MAX_SAFE_INTEGER](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Number/MAX_SAFE_INTEGER) 2<sup>53</sup> – 1</code>.
    const MAX: u64 = (1 << 53) - 1;
}

impl Serialize for SafeInteger {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(self.0) // we enforce the max at creation
    }
}

impl<'de> Deserialize<'de> for SafeInteger {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match u64::deserialize(deserializer)? {
            x if x <= Self::MAX => Ok(SafeInteger(x)),
            x => Err(de::Error::custom(format_args!("{x} > `Number.MAX_SAFE_INTEGER`"))),
        }
    }
}

impl Output for SafeInteger {
    const __SHAPE: Shape = Shape::Integer;
}

impl Input for SafeInteger {
    const __SHAPE: Shape = Shape::Integer;
}

/// What TypeScript sends.
///
/// `T` is a [`Header`] until [`Messages::parse`] adds the request.
#[derive(Debug, Deserialize, Input)]
#[serde(tag = "kind", content = "value")]
pub enum Message<T> {
    /// Starts a call or async iterator.
    Start(T),

    /// Asks an async iterator for its next value.
    Next(SafeInteger),

    /// Stops a call or async iterator.
    Cancel(SafeInteger),
}

/// Everything about a request except its JSON.
///
/// The request goes on the next line, so we never splice JSON by hand.
#[derive(Debug, Deserialize, Input)]
pub struct Header {
    pub(crate) id: SafeInteger,
    pub(crate) kind: Kind,
    pub(crate) procedure: String,
}

/// How to answer a request.
#[derive(Debug, Deserialize, Input)]
pub(crate) enum Kind {
    /// With a [`Reply::Call`].
    Call,

    /// With a [`Reply::AsyncIter`] for each [`Message::Next`], until a [`Step::End`].
    AsyncIter,
}

#[derive(Debug)]
pub(crate) struct Start {
    pub(crate) header: Header,
    pub(crate) request: Request,
}

/// A request's unparsed JSON.
#[derive(Debug)]
pub struct Request(String);

impl Request {
    pub(crate) fn new(json: &str) -> Self {
        Self(json.to_owned())
    }

    pub(crate) fn parse<P: DeserializeOwned>(self) -> Result<P, Outcome> {
        serde_json::from_str(&self.0).map_err(Outcome::invalid)
    }
}

/// The messages in one send, in order.
///
/// Each is a line of JSON, with a request on the line after its [`Header`].
///
/// ```json
/// {"kind":"Start","value":{"id":7,"kind":"Call","procedure":"todos::Add"}}
/// {"title":"buy milk"}
/// {"kind":"Next","value":3}
/// ```
#[derive(Debug)]
pub struct Messages(pub(crate) Vec<Message<Start>>);

impl Messages {
    /// Reads a send's body.
    ///
    /// # Errors
    ///
    /// `body` is malformed.
    pub fn parse(body: &[u8]) -> Result<Self, Error> {
        let mut lines = str::from_utf8(body).map_err(Error::utf8)?.lines();
        let mut messages = Vec::new();
        while let Some(line) = lines.next() {
            messages.push(match serde_json::from_str(line).map_err(Error::malformed)? {
                Message::Start(header) => {
                    let request = lines.next().ok_or_else(|| Error::no_request(&header))?;
                    Message::Start(Start { header, request: Request::new(request) })
                }
                Message::Next(id) => Message::Next(id),
                Message::Cancel(id) => Message::Cancel(id),
            });
        }

        Ok(Self(messages))
    }
}

/// What TypeScript gets from a poll.
#[derive(Debug, Serialize, Output)]
pub struct Answer {
    pub(crate) id: SafeInteger,
    pub(crate) reply: Reply,
}

/// What happened to a request.
#[derive(Debug, Serialize, Output)]
#[serde(tag = "kind", content = "value")]
pub(crate) enum Reply {
    /// How a call went.
    Call(Outcome),

    /// How a [`Message::Next`] went.
    AsyncIter(Step),
}

/// What an async iterator gets for each [`Message::Next`].
#[derive(Debug, Serialize, Output)]
#[serde(tag = "kind", content = "value")]
pub(crate) enum Step {
    /// The next value.
    Next(Box<RawValue>),

    /// The end, with the error or rejection that caused it, if any.
    End(Option<Outcome>),
}

/// A handler's result, or why there isn't one.
#[derive(Debug, Serialize, Output)]
#[serde(tag = "kind", content = "value")]
pub enum Outcome {
    /// The handler's `Ok`.
    Value(Box<RawValue>),

    /// The handler's `Err`.
    Error(Box<RawValue>),

    /// Why there's no result, to be thrown in TypeScript.
    Reject(Rejection),
}

impl Outcome {
    /// Reject as [`Rejection::Invalid`].
    pub fn invalid(error: serde_json::Error) -> Self {
        Outcome::Reject(Rejection::Invalid(error.to_string()))
    }

    /// Reject as [`Rejection::Unencodable`].
    pub fn unencodable(error: serde_json::Error) -> Self {
        Outcome::Reject(Rejection::Unencodable(error.to_string()))
    }
}

/// Why a request got no result.
#[derive(Debug, Serialize, Output)]
#[serde(tag = "kind", content = "value")]
pub enum Rejection {
    /// The procedure has no handler for this kind of request.
    Unknown(String),

    /// Serde couldn't parse the request.
    Invalid(String),

    /// Serde couldn't encode the handler's result.
    Unencodable(String),

    /// The handler panicked.
    Panic(String),
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;

    use serde_json::value::RawValue;

    use super::{Answer, Messages, Outcome, Rejection, Reply, SafeInteger, Step};

    /// [`Number.MAX_SAFE_INTEGER`]'s example.
    ///
    /// [`Number.MAX_SAFE_INTEGER`]: https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Number/MAX_SAFE_INTEGER
    #[test]
    fn max_safe_integer() {
        let x = SafeInteger::MAX + 1;
        let y = SafeInteger::MAX + 2;

        insta::assert_snapshot!(SafeInteger::MAX, @"9007199254740991");
        insta::assert_snapshot!(x, @"9007199254740992");
        insta::assert_snapshot!(x as f64 == y as f64, @"true"); // Rust is also IEEE 754

        let max: SafeInteger = serde_json::from_str("9007199254740991").unwrap();
        insta::assert_snapshot!(serde_json::to_string(&max).unwrap(), @"9007199254740991");

        let error = serde_json::from_str::<SafeInteger>("9007199254740992").unwrap_err();
        insta::assert_snapshot!(error, @"9007199254740992 > `Number.MAX_SAFE_INTEGER`");
    }

    #[test]
    fn every_message_kind() {
        let lines = [
            r#"{"kind":"Start","value":{"id":7,"kind":"Call","procedure":"buy"}}"#,
            r#"{"generator":"drill"}"#,
            r#"{"kind":"Start","value":{"id":8,"kind":"AsyncIter","procedure":"resources"}}"#,
            r#"{"resource":"ore"}"#,
            r#"{"kind":"Next","value":8}"#,
            r#"{"kind":"Cancel","value":8}"#,
        ];
        let Messages(messages) = Messages::parse(lines.join("\n").as_bytes()).unwrap();
        insta::assert_debug_snapshot!(messages, @r#"
        [
            Start(
                Start {
                    header: Header {
                        id: SafeInteger(
                            7,
                        ),
                        kind: Call,
                        procedure: "buy",
                    },
                    request: Request(
                        "{\"generator\":\"drill\"}",
                    ),
                },
            ),
            Start(
                Start {
                    header: Header {
                        id: SafeInteger(
                            8,
                        ),
                        kind: AsyncIter,
                        procedure: "resources",
                    },
                    request: Request(
                        "{\"resource\":\"ore\"}",
                    ),
                },
            ),
            Next(
                SafeInteger(
                    8,
                ),
            ),
            Cancel(
                SafeInteger(
                    8,
                ),
            ),
        ]
        "#);
    }

    #[test]
    fn every_answer_kind() {
        let json = |json: &str| RawValue::from_string(json.into()).unwrap();
        let answer =
            |id, reply| serde_json::to_string(&Answer { id: SafeInteger(id), reply }).unwrap();
        let answers = [
            answer(0, Reply::Call(Outcome::Value(json("4")))),
            answer(1, Reply::Call(Outcome::Error(json(r#""not enough ore""#)))),
            answer(2, Reply::AsyncIter(Step::Next(json("7")))),
            answer(2, Reply::AsyncIter(Step::End(None))),
            answer(
                3,
                Reply::Call(Outcome::Reject(Rejection::Unknown("no handler for `sell`".into()))),
            ),
            answer(4, Reply::Call(Outcome::Reject(Rejection::Invalid("trailing comma".into())))),
            answer(
                5,
                Reply::Call(Outcome::Reject(Rejection::Unencodable("key must be a string".into()))),
            ),
            answer(
                6,
                Reply::AsyncIter(Step::End(Some(Outcome::Reject(Rejection::Panic(
                    "the mine flooded".into(),
                ))))),
            ),
        ];
        insta::assert_snapshot!(answers.join("\n"), @r#"
        {"id":0,"reply":{"kind":"Call","value":{"kind":"Value","value":4}}}
        {"id":1,"reply":{"kind":"Call","value":{"kind":"Error","value":"not enough ore"}}}
        {"id":2,"reply":{"kind":"AsyncIter","value":{"kind":"Next","value":7}}}
        {"id":2,"reply":{"kind":"AsyncIter","value":{"kind":"End","value":null}}}
        {"id":3,"reply":{"kind":"Call","value":{"kind":"Reject","value":{"kind":"Unknown","value":"no handler for `sell`"}}}}
        {"id":4,"reply":{"kind":"Call","value":{"kind":"Reject","value":{"kind":"Invalid","value":"trailing comma"}}}}
        {"id":5,"reply":{"kind":"Call","value":{"kind":"Reject","value":{"kind":"Unencodable","value":"key must be a string"}}}}
        {"id":6,"reply":{"kind":"AsyncIter","value":{"kind":"End","value":{"kind":"Reject","value":{"kind":"Panic","value":"the mine flooded"}}}}}
        "#);
    }

    #[test]
    fn every_malformed_body() {
        let header = r#"{"kind":"Start","value":{"id":7,"kind":"Call","procedure":"buy"}}"#;
        let bodies = [r#"{"batch":[]}"#.into(), header.to_string()];
        let errors = bodies.map(|body| Messages::parse(body.as_bytes()).unwrap_err().to_string());
        insta::assert_snapshot!(errors.join("\n"), @"
        can't read what was sent: missing field `kind` at line 1 column 12
        can't read what was sent: no request for `buy`
        ");
    }
}
