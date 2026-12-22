//! Rust <-> TypeScript.

use alloc::{
    boxed::Box,
    string::{String, ToString},
    vec::Vec,
};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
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
    const __SHAPE: Shape = Shape::Number;
}

impl Input for SafeInteger {
    const __SHAPE: Shape = Shape::Number;
}

/// Requests from TypeScript.
///
/// `value` comes last for [`RawValue`]'s deferred parsing.
#[derive(Debug, Deserialize, Input)]
#[serde(tag = "kind", content = "value")]
pub enum Message {
    /// Answered once.
    Call(SafeInteger, String, Box<RawValue>),

    /// Answered once per [`Next`](Self::Next).
    AsyncIter(SafeInteger, String, Box<RawValue>),

    /// Pulls one value.
    Next(SafeInteger),

    /// Abort a call or async iterator's task.
    Cancel(SafeInteger),
}

/// A send's messages, in the order TypeScript sent them.
#[derive(Debug)]
pub struct Messages(pub(crate) Vec<Message>);

impl Messages {
    /// Reads a send's body.
    ///
    /// # Errors
    ///
    /// `body` is malformed.
    pub fn parse(body: &[u8]) -> Result<Self, Error> {
        serde_json::from_slice(body).map(Self).map_err(Error::malformed)
    }
}

/// What a poll returns.
#[derive(Debug, Serialize, Output)]
#[serde(tag = "kind", content = "value")]
pub enum Frame {
    /// Answers a [`Message::Call`].
    Call(SafeInteger, Answer),

    /// Answers a [`Message::Next`].
    ///
    /// `None` after an async iterator's last value.
    Next(SafeInteger, Option<Answer>),
}

/// What a frame answers its message with.
#[derive(Debug, Serialize, Output)]
#[serde(tag = "kind", content = "value")]
pub enum Answer {
    /// A handler's `Ok`.
    Value(Box<RawValue>),

    /// A handler's `Err`, which no frame follows.
    Error(Box<RawValue>),

    /// [`taba`](crate)'s own failure, rejected in TypeScript.
    Reject(Rejection),
}

impl Answer {
    /// Reject as [`Rejection::Invalid`].
    pub fn invalid(error: serde_json::Error) -> Self {
        Answer::Reject(Rejection::Invalid(error.to_string()))
    }

    /// Reject as [`Rejection::Unencodable`].
    pub fn unencodable(error: serde_json::Error) -> Self {
        Answer::Reject(Rejection::Unencodable(error.to_string()))
    }
}

/// Why [`taba`](crate) rejected a request.
#[derive(Debug, Serialize, Output)]
#[serde(tag = "kind", content = "value")]
pub enum Rejection {
    /// A request no handler answers, and why.
    Unknown(String),

    /// A request serde can't parse, and why.
    Invalid(String),

    /// A handler's result serde can't encode, and why.
    Unencodable(String),

    /// A handler's panic.
    Panic(String),
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use serde_json::value::RawValue;

    use super::{Answer, Frame, Message, Messages, Rejection, SafeInteger};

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
        let batch = r#"[
            {"kind":"Call","value":[7,"buy",{"generator":"drill"}]},
            {"kind":"AsyncIter","value":[8,"resources",{"resource":"ore"}]},
            {"kind":"Next","value":8},
            {"kind":"Cancel","value":8}
        ]"#;
        let batch: Vec<Message> = serde_json::from_str(batch).unwrap();
        insta::assert_debug_snapshot!(batch, @r#"
        [
            Call(
                SafeInteger(
                    7,
                ),
                "buy",
                RawValue(
                    {"generator":"drill"},
                ),
            ),
            AsyncIter(
                SafeInteger(
                    8,
                ),
                "resources",
                RawValue(
                    {"resource":"ore"},
                ),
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
    fn every_frame_kind() {
        let json = |json: &str| RawValue::from_string(json.into()).unwrap();
        let frames = [
            Frame::Call(SafeInteger(0), Answer::Value(json("4"))),
            Frame::Call(SafeInteger(1), Answer::Error(json(r#""not enough ore""#))),
            Frame::Next(SafeInteger(2), None),
            Frame::Call(
                SafeInteger(3),
                Answer::Reject(Rejection::Unknown("no handler for `sell`".into())),
            ),
            Frame::Call(
                SafeInteger(4),
                Answer::Reject(Rejection::Invalid("trailing comma".into())),
            ),
            Frame::Call(
                SafeInteger(5),
                Answer::Reject(Rejection::Unencodable("key must be a string".into())),
            ),
            Frame::Call(
                SafeInteger(6),
                Answer::Reject(Rejection::Panic("the mine flooded".into())),
            ),
        ];
        let frames = frames.map(|frame| serde_json::to_string(&frame).unwrap());
        insta::assert_snapshot!(frames.join("\n"), @r#"
        {"kind":"Call","value":[0,{"kind":"Value","value":4}]}
        {"kind":"Call","value":[1,{"kind":"Error","value":"not enough ore"}]}
        {"kind":"Next","value":[2,null]}
        {"kind":"Call","value":[3,{"kind":"Reject","value":{"kind":"Unknown","value":"no handler for `sell`"}}]}
        {"kind":"Call","value":[4,{"kind":"Reject","value":{"kind":"Invalid","value":"trailing comma"}}]}
        {"kind":"Call","value":[5,{"kind":"Reject","value":{"kind":"Unencodable","value":"key must be a string"}}]}
        {"kind":"Call","value":[6,{"kind":"Reject","value":{"kind":"Panic","value":"the mine flooded"}}]}
        "#);
    }

    #[test]
    fn a_malformed_body_says_why() {
        let error = Messages::parse(br#"{"batch":[]}"#).unwrap_err();
        insta::assert_snapshot!(error, @"can't read what was sent: invalid type: map, expected a sequence at line 1 column 0");
    }
}
