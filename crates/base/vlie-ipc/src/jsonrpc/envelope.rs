// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a message is, read from its top-level members alone.

use std::fmt;

use serde::Deserialize;
use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::value::RawValue;
use serde_json::{Value, json};

use super::Frame;

/// The JSON-RPC error code for a body that isn't JSON.
const PARSE_ERROR: i32 = -32700;

/// The JSON-RPC error code for JSON that isn't a valid message.
const INVALID_REQUEST: i32 = -32600;

/// The JSON-RPC error code for a response that can't be given.
pub const INTERNAL_ERROR: i32 = -32603;

/// The ID of a request, a string or an integer in the range LSP gives one.
#[derive(Copy, Clone, Debug)]
pub struct Id<'a>(&'a RawValue);

impl<'a> Id<'a> {
    /// The ID as it is written in the message.
    #[must_use]
    pub fn raw(self) -> &'a str {
        self.0.get()
    }

    /// The ID as a value, equal for two spellings of one ID.
    #[must_use]
    pub fn to_value(self) -> Value {
        serde_json::from_str(self.raw()).unwrap_or_default()
    }

    fn read(raw: &'a RawValue) -> Option<Self> {
        let text = raw.get();
        let valid = if text.starts_with('"') {
            serde_json::from_str::<String>(text).is_ok()
        } else {
            serde_json::from_str::<i32>(text).is_ok()
        };
        valid.then_some(Self(raw))
    }
}

/// A valid message with its payloads left as they were written, however deeply they nest.
#[derive(Clone, Debug)]
pub enum Envelope<'a> {
    /// A call that expects an answer.
    Request {
        /// What the answer has to name.
        id: Id<'a>,
        /// What is called.
        method: String,
        /// Its parameters.
        params: Option<&'a RawValue>,
    },
    /// A call that expects no answer.
    Notification {
        /// What is called.
        method: String,
        /// Its parameters.
        params: Option<&'a RawValue>,
    },
    /// The answer to a request of the receiver.
    Response {
        /// The request it answers.
        id: Id<'a>,
        /// The result, or the error object.
        outcome: Result<&'a RawValue, &'a RawValue>,
    },
    /// The sender's report that it couldn't read some message of the receiver. It is never
    /// answered, so that two peers don't report each other's reports.
    Report {
        /// The error object.
        error: &'a RawValue,
    },
}

/// A message that can't be taken, and what its two sides are told.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct Rejection {
    /// The JSON-RPC error code.
    pub code: i32,
    /// What is wrong.
    pub message: String,
    /// The ID of the rejected request as it was written, when it has one an answer can name.
    pub request: Option<String>,
    /// The ID a rejected response names, whose request gets no other answer.
    pub response_to: Option<Value>,
}

impl Rejection {
    fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            request: None,
            response_to: None,
        }
    }

    /// The body of the error response the sender gets.
    #[must_use]
    pub fn answer(&self) -> Vec<u8> {
        let id = self.request.as_deref().unwrap_or("null");
        let error = json!({"code": self.code, "message": self.message});
        format!(r#"{{"jsonrpc":"2.0","id":{id},"error":{error}}}"#).into_bytes()
    }

    /// The body of the error response with `code` that ends the request a rejected response named.
    #[must_use]
    pub fn failure(&self, code: i32) -> Option<Vec<u8>> {
        let id = self.response_to.as_ref()?;
        let error = json!({"code": code, "message": self.message});
        Some(format!(r#"{{"jsonrpc":"2.0","id":{id},"error":{error}}}"#).into_bytes())
    }
}

impl<'a> Envelope<'a> {
    /// Reads the envelope of `frame`.
    ///
    /// # Errors
    ///
    /// Returns what to answer when the body is no JSON or no single valid message.
    pub fn read(frame: &'a Frame) -> Result<Self, Rejection> {
        if !frame.utf8 {
            return Err(Rejection::new(
                PARSE_ERROR,
                "the message declares an encoding other than UTF-8",
            ));
        }
        let text = std::str::from_utf8(&frame.body)
            .map_err(|_| Rejection::new(PARSE_ERROR, "the message isn't UTF-8"))?;
        let members = match serde_json::from_str(text) {
            Ok(Body::Object(members)) => members,
            Ok(Body::Batch) => {
                return Err(Rejection::new(
                    INVALID_REQUEST,
                    "LSP has no batches; send each message in a frame of its own",
                ));
            }
            Ok(Body::Scalar) => {
                return Err(Rejection::new(
                    INVALID_REQUEST,
                    "a message must be a JSON object",
                ));
            }
            Err(error) => return Err(Rejection::new(PARSE_ERROR, error.to_string())),
        };
        members.envelope()
    }

    /// The rejection of this message for a reason its envelope doesn't show, such as a payload that
    /// can't be decoded.
    #[must_use]
    pub fn reject(&self, message: impl Into<String>) -> Rejection {
        let mut rejection = Rejection::new(INVALID_REQUEST, message);
        match self {
            Self::Request { id, .. } => rejection.request = Some(id.raw().to_owned()),
            Self::Response { id, .. } => rejection.response_to = Some(id.to_value()),
            Self::Notification { .. } | Self::Report { .. } => {}
        }
        rejection
    }
}

/// The top level of a body.
enum Body<'a> {
    Object(Members<'a>),
    Batch,
    Scalar,
}

/// The members of a message, each as it was written.
#[derive(Default)]
struct Members<'a> {
    jsonrpc: Option<&'a RawValue>,
    id: Option<&'a RawValue>,
    method: Option<&'a RawValue>,
    params: Option<&'a RawValue>,
    result: Option<&'a RawValue>,
    error: Option<&'a RawValue>,
    repeated: bool,
}

impl<'a> Members<'a> {
    fn envelope(self) -> Result<Envelope<'a>, Rejection> {
        let invalid = |message: &str| Rejection::new(INVALID_REQUEST, message);
        if self.repeated {
            // Which of the two counts is anyone's guess, the ID's included.
            return Err(invalid("a member of the message is repeated"));
        }
        let versioned = self.jsonrpc.is_some_and(|version| {
            serde_json::from_str(version.get()).is_ok_and(|v: String| v == "2.0")
        });
        let version_error = "the message must have \"jsonrpc\": \"2.0\"";
        let id = self.id.and_then(Id::read);
        let Some(method) = self.method else {
            return self.response(id).and_then(|response| {
                if versioned {
                    Ok(response)
                } else {
                    Err(response.reject(version_error))
                }
            });
        };
        let mut rejected = invalid(version_error);
        // An answer can name a decoded string or a number finite as f64, also one
        // no LSP request may have. The range is independent of serde_json features.
        rejected.request = self
            .id
            .filter(|id| {
                let text = id.get();
                if text.starts_with('"') {
                    serde_json::from_str::<String>(text).is_ok()
                } else {
                    text.parse::<f64>().is_ok_and(f64::is_finite)
                }
            })
            .map(|id| id.get().to_owned());
        if !versioned {
            return Err(rejected);
        }
        let Ok(method) = serde_json::from_str::<String>(method.get()) else {
            rejected.message = "the method must be a string".to_owned();
            return Err(rejected);
        };
        let params = self.params;
        match (self.id, id) {
            (None, _) => Ok(Envelope::Notification { method, params }),
            (Some(_), Some(id)) => Ok(Envelope::Request { id, method, params }),
            (Some(_), None) => {
                rejected.message =
                    "a request ID must be a string or an integer of at most 32 bits".to_owned();
                Err(rejected)
            }
        }
    }

    /// Reads a message without a method. A `null` member that a client writes for an absent one
    /// counts as absent, except that `null` is a result where there is no error.
    fn response(&self, id: Option<Id<'a>>) -> Result<Envelope<'a>, Rejection> {
        let error = self.error.filter(|error| error.get() != "null");
        let mut rejected = Rejection::new(INVALID_REQUEST, String::new());
        rejected.response_to = id.map(Id::to_value);
        let problem = match (self.result, error, id) {
            (None, None, _) => "the message has neither a method, a result nor an error",
            (Some(result), Some(_), _) if result.get() != "null" => {
                "a response has a result or an error, not both"
            }
            (_, Some(error), _) if serde_json::from_str::<ErrorObject>(error.get()).is_err() => {
                "a response error needs an integer code and a message"
            }
            (_, Some(error), None) if self.id.is_none_or(|id| id.get() == "null") => {
                return Ok(Envelope::Report { error });
            }
            (_, _, None) => "a response must name a request ID",
            (_, Some(error), Some(id)) => {
                return Ok(Envelope::Response {
                    id,
                    outcome: Err(error),
                });
            }
            (Some(result), None, Some(id)) => {
                return Ok(Envelope::Response {
                    id,
                    outcome: Ok(result),
                });
            }
        };
        problem.clone_into(&mut rejected.message);
        Err(rejected)
    }
}

/// The members an error object must have.
#[derive(Deserialize)]
struct ErrorObject {
    #[serde(rename = "code")]
    _code: i32,
    #[serde(rename = "message")]
    _message: String,
}

#[derive(Deserialize)]
#[serde(field_identifier, rename_all = "lowercase")]
enum Member {
    Jsonrpc,
    Id,
    Method,
    Params,
    Result,
    Error,
    #[serde(other)]
    Other,
}

impl<'de> Deserialize<'de> for Body<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(BodyVisitor)
    }
}

struct BodyVisitor;

impl<'de> Visitor<'de> for BodyVisitor {
    type Value = Body<'de>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a message")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut members = Members::default();
        while let Some(member) = map.next_key()? {
            let slot = match member {
                Member::Jsonrpc => &mut members.jsonrpc,
                Member::Id => &mut members.id,
                Member::Method => &mut members.method,
                Member::Params => &mut members.params,
                Member::Result => &mut members.result,
                Member::Error => &mut members.error,
                Member::Other => {
                    map.next_value::<IgnoredAny>()?;
                    continue;
                }
            };
            members.repeated |= slot.replace(map.next_value()?).is_some();
        }
        Ok(Body::Object(members))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Self::Value, A::Error> {
        while items.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Body::Batch)
    }

    fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
        Ok(Body::Scalar)
    }

    fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
        Ok(Body::Scalar)
    }

    fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
        Ok(Body::Scalar)
    }

    fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
        Ok(Body::Scalar)
    }

    fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
        Ok(Body::Scalar)
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(Body::Scalar)
    }
}
