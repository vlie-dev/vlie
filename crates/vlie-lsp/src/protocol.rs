// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The editor-facing custom protocol advertised by `initialize`.

use gen_lsp_types::{Notification, Request};
use serde_json::{Value, json};

use crate::debug::{ItemTreeRequest, MetricsRequest, SyntaxTreeRequest};

pub(crate) mod initialization;

/// The methods of every custom request the server answers, as the
/// `initialize` result lists them (REQ-9958).
pub const CUSTOM_REQUESTS: [&str; 4] = [
    SyntaxTreeRequest::METHOD.as_str(),
    ItemTreeRequest::METHOD.as_str(),
    MetricsRequest::METHOD.as_str(),
    crate::text_search::TextSearchRequest::METHOD.as_str(),
];

/// The methods of every custom request the server sends to a client that
/// declares it, as the `initialize` result lists them.
pub const SERVER_REQUESTS: [&str; 1] = [crate::refactor_options::InputRequest::METHOD.as_str()];

/// Version of the editor-facing custom protocol, independent of IPC.
pub const EDITOR_PROTOCOL: u32 = 13;

/// The `experimental` server capability that lists Vlie's protocol extensions.
pub fn experimental() -> Value {
    json!({"vlie": {
        "protocol": EDITOR_PROTOCOL,
        "requests": CUSTOM_REQUESTS,
        "serverRequests": SERVER_REQUESTS,
        "commands": crate::commands::options().commands,
        "settings": crate::workspace::SETTINGS.map(|setting| format!("vlie.{}", setting.key)),
        "initializationOptions": initialization::keys(),
        "uriSchemes": [crate::uri::LIBRARY_SCHEME],
        "notifications": [crate::sync::SyncStatusNotification::METHOD.as_str()],
    }})
}
