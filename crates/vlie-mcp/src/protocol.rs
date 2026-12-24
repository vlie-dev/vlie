// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use serde_json::{Value, json};

use crate::{EvalOptions, EvalOutcome};

pub(crate) const MODERN: &str = "2026-07-28";
const LEGACY: &str = "2025-11-25";
const PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const TOOL: &str = "vlie_eval";
const API_URI: &str = "vlie://api";
/// Leaves room for the modern result shell, maximum-width omission counts,
/// and at least one escaped character in a partial text block. Shrinking it
/// can make a correctable error unreadable.
pub(crate) const MIN_OUTPUT_BYTES: usize = 256;
/// Maximum and default tool-result size. Raising it allows larger payloads
/// into the client's transport and model context.
pub(crate) const MAX_OUTPUT_BYTES: usize = 65_536;

pub(crate) struct RpcError {
    code: i32,
    message: &'static str,
    data: Option<Value>,
}

impl RpcError {
    pub(crate) const fn new(code: i32, message: &'static str) -> Self {
        Self {
            code,
            message,
            data: None,
        }
    }

    fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    pub(crate) fn response(self, id: Option<&Value>) -> Value {
        let mut error = json!({"code":self.code,"message":self.message});
        if let Some(data) = self.data {
            error["data"] = data;
        }
        let mut response = json!({"jsonrpc":"2.0","error":error});
        if let Some(id) = id {
            response["id"] = id.clone();
        }
        response
    }
}

pub(crate) fn success(id: &Value, result: &Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":result})
}

pub(crate) fn is_id(value: &Value) -> bool {
    value.is_string() || value.is_i64() || value.is_u64()
}

pub(crate) enum Action {
    Reply(Value),
    Eval {
        script: String,
        options: EvalOptions,
        progress_token: Option<Value>,
    },
    ToolError(EvalOutcome, usize),
}

#[derive(Default, PartialEq, Eq)]
enum LegacyState {
    #[default]
    New,
    AwaitingInitialized,
    Ready,
}

#[derive(Default)]
pub(crate) struct Protocol {
    legacy: LegacyState,
}

impl Protocol {
    pub(crate) fn initialized(&mut self) {
        if self.legacy == LegacyState::AwaitingInitialized {
            self.legacy = LegacyState::Ready;
        }
    }

    pub(crate) fn modern_request(&self, method: &str, params: &Value) -> Result<bool, RpcError> {
        let meta = &params["_meta"];
        if let Some(version) = meta.get(PROTOCOL_VERSION) {
            let Some(version) = version.as_str() else {
                return Err(invalid_params());
            };
            if version != MODERN && version != LEGACY {
                return Err(RpcError::new(-32022, "Unsupported protocol version")
                    .with_data(json!({"supported":[MODERN, LEGACY],"requested":version})));
            }
            if version == MODERN {
                return if meta[CLIENT_CAPABILITIES].is_object() {
                    Ok(true)
                } else {
                    Err(invalid_params())
                };
            }
        }
        if method == "server/discover" {
            return Err(invalid_params());
        }
        if method == "initialize"
            || self.legacy == LegacyState::Ready
            || method == "ping" && self.legacy == LegacyState::AwaitingInitialized
        {
            return Ok(false);
        }
        Err(invalid_params())
    }

    pub(crate) fn request(
        &mut self,
        method: &str,
        params: &Value,
        modern: bool,
        root: &Path,
        version: &str,
        api: impl FnOnce() -> String,
    ) -> Result<Action, RpcError> {
        let capabilities = || json!({"tools":{},"resources":{}});
        let info = || json!({"name":"vlie","version":version});
        let response = match method {
            "server/discover" if modern => cacheable(json!({
                "supportedVersions":[MODERN, LEGACY], "capabilities":capabilities(),
                "_meta":{"io.modelcontextprotocol/serverInfo":info()}
            })),
            "initialize" if !modern && self.legacy == LegacyState::New => {
                let client = &params["clientInfo"];
                if !params["protocolVersion"].is_string()
                    || !params["capabilities"].is_object()
                    || !client["name"].is_string()
                    || !client["version"].is_string()
                {
                    return Err(invalid_params());
                }
                self.legacy = LegacyState::AwaitingInitialized;
                cacheable(json!({
                    "protocolVersion":LEGACY, "capabilities":capabilities(), "serverInfo":info()
                }))
            }
            "ping" if !modern => json!({}),
            "tools/list" => {
                validate_cursor(params)?;
                cacheable(tool_list())
            }
            "resources/list" => {
                validate_cursor(params)?;
                cacheable(json!({"resources":[{
                    "uri":API_URI,"name":"Vlie API","mimeType":"text/plain"
                }]}))
            }
            "resources/templates/list" => {
                validate_cursor(params)?;
                cacheable(json!({"resourceTemplates":[]}))
            }
            "resources/read" => {
                if params["uri"] != API_URI {
                    return Err(invalid_params());
                }
                cacheable(json!({"contents":[{
                    "uri":API_URI,"mimeType":"text/plain","text":api()
                }]}))
            }
            "tools/call" => return tool_call(params, root),
            _ => return Err(RpcError::new(-32601, "Method not found")),
        };
        Ok(Action::Reply(complete(response, modern)))
    }
}

fn invalid_params() -> RpcError {
    RpcError::new(-32602, "Invalid params")
}

fn validate_cursor(params: &Value) -> Result<(), RpcError> {
    // All lists fit in one page, so the server issues no cursor.
    if params.get("cursor").is_some() {
        return Err(invalid_params());
    }
    Ok(())
}

pub(crate) fn complete(mut result: Value, modern: bool) -> Value {
    if modern {
        result["resultType"] = json!("complete");
    }
    result
}

fn cacheable(mut result: Value) -> Value {
    result["ttlMs"] = json!(0);
    result["cacheScope"] = json!("private");
    result
}

fn tool_list() -> Value {
    json!({"tools":[{
        "name":TOOL,
        "description":"Evaluate a read-only Starlark script against the workspace.",
        "inputSchema":{
            "type":"object",
            "required":["script"],
            "additionalProperties":false,
            "properties":{
                "script":{"type":"string"},
                "mode":{"type":"string","enum":["read_only"],"default":"read_only"},
                "verify":{"type":"boolean","default":false},
                "max_output_bytes":{
                    "type":"integer","minimum":MIN_OUTPUT_BYTES,"maximum":MAX_OUTPUT_BYTES,
                    "default":MAX_OUTPUT_BYTES
                },
                "max_steps":{"type":"integer","minimum":1,"maximum":u64::MAX}
            }
        },
        "annotations":{"destructiveHint":true,"readOnlyHint":false}
    }]})
}

fn tool_call(params: &Value, root: &Path) -> Result<Action, RpcError> {
    if params["name"] != TOOL {
        return Err(invalid_params());
    }
    let empty = serde_json::Map::new();
    let arguments = match params.get("arguments") {
        Some(arguments) => arguments.as_object().ok_or_else(invalid_params)?,
        None => &empty,
    };
    let progress_token = params["_meta"].get("progressToken");
    let limit = match arguments.get("max_output_bytes") {
        Some(value) => value.as_u64().and_then(|n| usize::try_from(n).ok()),
        None => Some(MAX_OUTPUT_BYTES),
    };
    let Some(limit) = limit.filter(|n| (MIN_OUTPUT_BYTES..=MAX_OUTPUT_BYTES).contains(n)) else {
        return Ok(Action::ToolError(
            EvalOutcome::error(format!(
                "max_output_bytes must be an integer from {MIN_OUTPUT_BYTES} to {MAX_OUTPUT_BYTES}"
            )),
            MAX_OUTPUT_BYTES,
        ));
    };
    let invalid_argument = |message| Ok(Action::ToolError(EvalOutcome::error(message), limit));
    if arguments.keys().any(|key| {
        !matches!(
            key.as_str(),
            "script" | "mode" | "verify" | "max_output_bytes" | "max_steps"
        )
    }) {
        return invalid_argument("Unknown vlie_eval argument");
    }
    let Some(script) = arguments.get("script").and_then(Value::as_str) else {
        return invalid_argument("script must be a string");
    };
    if arguments
        .get("mode")
        .is_some_and(|mode| mode != "read_only")
    {
        return invalid_argument("mode must be read_only");
    }
    let verify = match arguments.get("verify") {
        Some(value) => {
            let Some(verify) = value.as_bool() else {
                return invalid_argument("verify must be a boolean");
            };
            verify
        }
        None => false,
    };
    let max_steps = if let Some(value) = arguments.get("max_steps") {
        let Some(steps) = value.as_u64().filter(|steps| *steps > 0) else {
            return invalid_argument("max_steps must be a positive integer");
        };
        Some(steps)
    } else {
        None
    };
    Ok(Action::Eval {
        script: script.to_owned(),
        options: EvalOptions {
            root: root.to_owned(),
            verify,
            max_output_bytes: limit,
            max_steps,
        },
        progress_token: progress_token.cloned(),
    })
}
