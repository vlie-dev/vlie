// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::borrow::Cow;
use std::panic::AssertUnwindSafe;
use std::path::Path;

use serde_json::{Map, Value, json};
use vlie_runtime::evaluation::{EvalMode, Verify};

use crate::{Code, EvalHost, EvalOptions, EvalOutcome};

pub(crate) const MODERN: &str = "2026-07-28";
const LEGACY: &str = "2025-11-25";
const PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const CLIENT_INFO: &str = "io.modelcontextprotocol/clientInfo";
const TOOL: &str = "vlie_eval";
const API_URI: &str = "vlie://api";
/// What a script's resource URI starts with, before its name.
const SCRIPT_URI: &str = "vlie://scripts/";
/// The media type of a script's resource, its argument schema.
const SCHEMA_TYPE: &str = "application/schema+json";
const LOG_LEVEL: &str = "io.modelcontextprotocol/logLevel";
/// The severities of a log message, the least severe first.
const LOG_LEVELS: [&str; 8] = [
    "debug",
    "info",
    "notice",
    "warning",
    "error",
    "critical",
    "alert",
    "emergency",
];
/// The severity of what a script prints.
pub(crate) const PRINT_LEVEL: &str = "info";
/// Leaves room for the modern result shell, maximum-width omission counts,
/// and at least one escaped character in a partial text block. Shrinking it
/// can make a correctable error unreadable.
pub const MIN_OUTPUT_BYTES: usize = 256;
/// Maximum and default tool-result size. A script's result has at most
/// 60,000 characters of up to four bytes each, escapes included, so the
/// largest one the host gives still fits whole. Raising it allows larger
/// payloads into the client's transport and model context.
pub const MAX_OUTPUT_BYTES: usize = 262_144;

pub(crate) struct RpcError {
    code: i32,
    message: Cow<'static, str>,
    data: Option<Value>,
}

impl RpcError {
    pub(crate) const fn new(code: i32, message: &'static str) -> Self {
        Self {
            code,
            message: Cow::Borrowed(message),
            data: None,
        }
    }

    /// The refusal of a call the user's trust would allow.
    pub(crate) fn untrusted(message: String) -> Self {
        Self {
            code: -32010,
            message: Cow::Owned(message),
            data: None,
        }
    }

    /// The refusal of a call with invalid parameters (REQ-0671).
    pub(crate) fn invalid_params(message: String) -> Self {
        Self {
            code: -32602,
            message: Cow::Owned(message),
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

/// Converts a resource-provider failure into a protocol error. A failed
/// listing cannot terminate the reader or erase the watch's last snapshot.
pub(crate) fn resource_value<T>(read: impl FnOnce() -> T) -> Result<T, RpcError> {
    // The provider returns owned data. A failed read publishes no partial
    // result and the caller retains its previous snapshot.
    vlie_runtime::isolation::catch(AssertUnwindSafe(read))
        .map_err(|_| RpcError::new(-32603, "Resource provider failed"))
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
        code: Code,
        options: EvalOptions,
        progress_token: Option<Value>,
        /// Whether the client wants what the script prints.
        log: bool,
    },
    /// Keep the request open and tell its sender of changes.
    Listen {
        /// Whether the client asked for changes of the resource list.
        resources: bool,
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
    /// The level a `2025-11-25` client set, all of whose requests share it.
    legacy_log: Option<usize>,
}

impl Protocol {
    /// Completes the `2025-11-25` handshake. Returns whether it was open.
    pub(crate) fn initialized(&mut self) -> bool {
        let awaited = self.legacy == LegacyState::AwaitingInitialized;
        if awaited {
            self.legacy = LegacyState::Ready;
        }
        awaited
    }

    /// Whether a call with `params` wants what its script prints. A modern
    /// request opts into separate text output; a legacy client that set no
    /// level gets its print notifications.
    fn wants_print(&self, params: &Value, modern: bool) -> Result<bool, RpcError> {
        let threshold = if modern {
            match params["_meta"].get(LOG_LEVEL) {
                Some(level) => log_level(level)?,
                None => return Ok(false),
            }
        } else {
            self.legacy_log.unwrap_or_default()
        };
        Ok(log_level(&PRINT_LEVEL.into())? >= threshold)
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
                if !valid_client_capabilities(&meta[CLIENT_CAPABILITIES])
                    || meta
                        .get(CLIENT_INFO)
                        .is_some_and(|info| !valid_implementation(info))
                {
                    return Err(invalid_params());
                }
                if let Some(level) = meta.get(LOG_LEVEL) {
                    log_level(level)?;
                }
                // These methods support input-response parameters, but Vlie
                // never requests additional input or uses a request-state token.
                if matches!(method, "resources/read" | "tools/call")
                    && (params
                        .get("inputResponses")
                        .is_some_and(|value| !value.is_object())
                        || params
                            .get("requestState")
                            .is_some_and(|value| !value.is_string()))
                {
                    return Err(invalid_params());
                }
                return Ok(true);
            }
        }
        if [CLIENT_CAPABILITIES, CLIENT_INFO, LOG_LEVEL]
            .iter()
            .any(|key| meta.get(*key).is_some())
        {
            // Modern per-request metadata needs the modern revision, even
            // when the request explicitly names the legacy revision.
            return Err(invalid_params());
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
        host: &dyn EvalHost,
    ) -> Result<Action, RpcError> {
        let capabilities = || {
            let mut capabilities = json!({"tools":{},"resources":{"listChanged":true}});
            if !modern {
                capabilities["logging"] = json!({});
            }
            capabilities
        };
        let response = match method {
            "server/discover" if modern => cacheable(json!({
                "supportedVersions":[MODERN, LEGACY], "capabilities":capabilities()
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
                    "protocolVersion":LEGACY, "capabilities":capabilities(), "serverInfo":server_info(version)
                }))
            }
            "ping" if !modern => json!({}),
            "logging/setLevel" if !modern => {
                self.legacy_log = Some(log_level(&params["level"])?);
                json!({})
            }
            "subscriptions/listen" if modern => {
                let wanted = params["notifications"]
                    .as_object()
                    .ok_or_else(invalid_params)?;
                if [
                    "toolsListChanged",
                    "promptsListChanged",
                    "resourcesListChanged",
                ]
                .iter()
                .any(|key| wanted.get(*key).is_some_and(|value| !value.is_boolean()))
                    || wanted.get("resourceSubscriptions").is_some_and(|value| {
                        !value
                            .as_array()
                            .is_some_and(|uris| uris.iter().all(Value::is_string))
                    })
                {
                    return Err(invalid_params());
                }
                let resources = wanted
                    .get("resourcesListChanged")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                return Ok(Action::Listen { resources });
            }
            "tools/list" => {
                validate_cursor(params)?;
                cacheable(tool_list())
            }
            "resources/list" => {
                validate_cursor(params)?;
                let mut resources = vec![json!({
                    "uri":API_URI,"name":"Vlie API","mimeType":"text/plain"
                })];
                resources.extend(resource_value(|| host.scripts(root))?.into_iter().map(
                    |script| {
                        json!({
                            "uri":format!("{SCRIPT_URI}{}", script.name),
                            "name":script.name,
                            "description":script.description,
                            "mimeType":SCHEMA_TYPE
                        })
                    },
                ));
                cacheable(json!({"resources":resources}))
            }
            "resources/templates/list" => {
                validate_cursor(params)?;
                cacheable(json!({"resourceTemplates":[]}))
            }
            "resources/read" => {
                let uri = params["uri"].as_str().ok_or_else(invalid_params)?;
                let (kind, text) = if uri == API_URI {
                    (
                        "text/plain",
                        resource_value(|| host.api_reference().to_owned())?,
                    )
                } else {
                    let script = if let Some(name) = uri.strip_prefix(SCRIPT_URI) {
                        resource_value(|| host.scripts(root))?
                            .into_iter()
                            .find(|script| script.name == name)
                    } else {
                        None
                    };
                    let Some(script) = script else {
                        return Err(RpcError::new(-32602, "Resource not found")
                            .with_data(json!({"uri":uri})));
                    };
                    (SCHEMA_TYPE, format!("{:#}", script.arguments))
                };
                cacheable(json!({"contents":[{"uri":uri,"mimeType":kind,"text":text}]}))
            }
            "tools/call" => {
                let log = self.wants_print(params, modern)?;
                return tool_call(params, root, log);
            }
            _ => return Err(RpcError::new(-32601, "Method not found")),
        };
        let mut reply = complete(response, modern);
        if modern {
            reply["_meta"] = server_metadata(version);
        }
        Ok(Action::Reply(reply))
    }
}

/// Known client capability fields have the shapes in the modern schema;
/// extension and experimental settings are opaque objects.
fn valid_client_capabilities(capabilities: &Value) -> bool {
    capabilities.is_object()
        && ["roots", "sampling", "elicitation"]
            .iter()
            .all(|key| capabilities.get(*key).is_none_or(Value::is_object))
        && capabilities["roots"]
            .get("listChanged")
            .is_none_or(Value::is_boolean)
        && ["context", "tools"].iter().all(|key| {
            capabilities["sampling"]
                .get(*key)
                .is_none_or(Value::is_object)
        })
        && ["form", "url"].iter().all(|key| {
            capabilities["elicitation"]
                .get(*key)
                .is_none_or(Value::is_object)
        })
        && capabilities.get("experimental").is_none_or(|value| {
            value
                .as_object()
                .is_some_and(|settings| settings.values().all(Value::is_object))
        })
        && capabilities.get("extensions").is_none_or(|value| {
            value.as_object().is_some_and(|extensions| {
                extensions
                    .iter()
                    .all(|(key, settings)| valid_extension_key(key) && settings.is_object())
            })
        })
}

/// Extension identifiers require a prefix and follow the schema's metadata
/// key grammar. Unknown valid identifiers and settings are accepted.
fn valid_extension_key(key: &str) -> bool {
    let Some((prefix, name)) = key.split_once('/') else {
        return false;
    };
    let prefix_valid = prefix.split('.').all(|label| {
        let bytes = label.as_bytes();
        bytes.first().is_some_and(u8::is_ascii_alphabetic)
            && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
            && bytes
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
    });
    let bytes = name.as_bytes();
    let name_valid = bytes.is_empty()
        || bytes.first().is_some_and(u8::is_ascii_alphanumeric)
            && bytes.last().is_some_and(u8::is_ascii_alphanumeric)
            && bytes
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    prefix_valid && name_valid
}

/// Client identity is self-reported and never used to authorize a request.
/// Validate recognized fields without fetching or rendering its icons.
fn valid_implementation(info: &Value) -> bool {
    info["name"].is_string()
        && info["version"].is_string()
        && ["title", "description", "websiteUrl"]
            .iter()
            .all(|key| info.get(*key).is_none_or(Value::is_string))
        && info.get("icons").is_none_or(|value| {
            value.as_array().is_some_and(|icons| {
                icons.iter().all(|icon| {
                    icon["src"].is_string()
                        && icon.get("mimeType").is_none_or(Value::is_string)
                        && icon.get("sizes").is_none_or(|value| {
                            value
                                .as_array()
                                .is_some_and(|sizes| sizes.iter().all(Value::is_string))
                        })
                        && icon
                            .get("theme")
                            .is_none_or(|theme| matches!(theme.as_str(), Some("light" | "dark")))
                })
            })
        })
}

fn invalid_params() -> RpcError {
    RpcError::new(-32602, "Invalid params")
}

/// The rank of a log severity.
fn log_level(level: &Value) -> Result<usize, RpcError> {
    LOG_LEVELS
        .iter()
        .position(|known| level == known)
        .ok_or_else(invalid_params)
}

fn validate_cursor(params: &Value) -> Result<(), RpcError> {
    // All lists fit in one page, so the server issues no cursor.
    if params.get("cursor").is_some() {
        return Err(invalid_params());
    }
    Ok(())
}

fn server_info(version: &str) -> Value {
    json!({"name":"vlie","version":version})
}

/// The self-reported implementation identity in modern result metadata.
pub(crate) fn server_metadata(version: &str) -> Value {
    json!({"io.modelcontextprotocol/serverInfo":server_info(version)})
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
        "description":"Evaluate a Starlark script against the workspace and return its result as JSON. Give either `script`, the text, or `name`, a packaged script. A packaged transform is invoked by `name` too. Use `mode: dry_run` to preview transaction or transform edits or `mode: commit` to apply them atomically; `read_only` refuses them. Use `skills(search = \"English prompt\")` for workflows. Call `api()` first: it explains the script API one level at a time, as the resource vlie://api says. vlie://scripts/<name> gives the arguments of a packaged one.",
        "inputSchema":{
            "type":"object",
            "additionalProperties":false,
            "oneOf":[{"required":["script"]},{"required":["name"]}],
            "if":{"required":["base"]},
            "then":{"properties":{"mode":{"const":"read_only"},"disk":{"const":false}}},
            "properties":{
                "script":{"type":"string","description":"Starlark text to evaluate."},
                "name":{"type":"string","description":"A packaged script to run instead."},
                "args":{"type":"object","description":"The script's arguments by name."},
                "no_sync":{
                    "type":"boolean","default":false,
                    "description":"Answer from the last synced project model."
                },
                "disk":{
                    "type":"boolean","default":false,
                    "description":"Analyze saved files even when an editor has an unsaved buffer."
                },
                "base":{
                    "type":"string",
                    "description":"Analyze a Git ref through a read-only overlay without a worktree."
                },
                "mode":{"type":"string","enum":["read_only","dry_run","commit"],"default":"read_only"},
                "verify":{"type":"string","enum":["none","parse_ok","no_new_errors"],"default":"parse_ok"},
                "allow_dirty":{"type":"boolean","default":false},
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

fn tool_call(params: &Value, root: &Path, log: bool) -> Result<Action, RpcError> {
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
            "script"
                | "name"
                | "args"
                | "no_sync"
                | "disk"
                | "base"
                | "mode"
                | "verify"
                | "allow_dirty"
                | "max_output_bytes"
                | "max_steps"
        )
    }) {
        return invalid_argument("Unknown vlie_eval argument");
    }
    let text = |key: &str| match arguments.get(key) {
        Some(value) => value.as_str().map(|text| Some(text.to_owned())),
        None => Some(None),
    };
    let code = match (text("script"), text("name")) {
        (Some(Some(script)), Some(None)) => Code::Inline(script),
        (Some(None), Some(Some(name))) => Code::Packaged(name),
        (None, _) => return invalid_argument("script must be a string"),
        (_, None) => return invalid_argument("name must be a string"),
        _ => return invalid_argument("Give exactly one of script and name"),
    };
    let args = match arguments.get("args") {
        Some(Value::Object(args)) => args.clone(),
        Some(_) => return invalid_argument("args must be an object"),
        None => Map::new(),
    };
    let mode = match arguments.get("mode") {
        None => EvalMode::ReadOnly,
        Some(value) => match value.as_str().and_then(|mode| mode.parse().ok()) {
            Some(mode) => mode,
            None => return invalid_argument("mode must be read_only, dry_run or commit"),
        },
    };
    let flag = |key: &str| match arguments.get(key) {
        Some(value) => value.as_bool(),
        None => Some(false),
    };
    let verify = match arguments.get("verify") {
        None => Verify::ParseOk,
        Some(value) => match value.as_str().and_then(|verify| verify.parse().ok()) {
            Some(verify) => verify,
            None => return invalid_argument("verify must be none, parse_ok or no_new_errors"),
        },
    };
    let Some(allow_dirty) = flag("allow_dirty") else {
        return invalid_argument("allow_dirty must be a boolean");
    };
    let Some(no_sync) = flag("no_sync") else {
        return invalid_argument("no_sync must be a boolean");
    };
    let Some(disk) = flag("disk") else {
        return invalid_argument("disk must be a boolean");
    };
    let Some(base) = text("base") else {
        return invalid_argument("base must be a string");
    };
    if base.is_some() && mode != EvalMode::ReadOnly {
        return invalid_argument("base is read_only and cannot stage transactions");
    }
    if base.is_some() && disk {
        return invalid_argument("base and disk cannot be used together");
    }
    let max_steps = if let Some(value) = arguments.get("max_steps") {
        let Some(steps) = value.as_u64().filter(|steps| *steps > 0) else {
            return invalid_argument("max_steps must be a positive integer");
        };
        Some(steps)
    } else {
        None
    };
    Ok(Action::Eval {
        code,
        log,
        options: EvalOptions {
            root: root.to_owned(),
            args,
            no_sync,
            disk,
            base,
            mode,
            verify,
            allow_dirty,
            max_output_bytes: limit,
            max_steps,
        },
        progress_token: progress_token.cloned(),
    })
}
