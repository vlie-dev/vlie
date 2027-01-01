// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The editor-facing custom protocol advertised by `initialize`.

use gen_lsp_types::{ExecuteCommandOptions, WorkspaceOptions};
use serde_json::{Value, json};

pub mod initialization;

/// Custom request method for inspecting a document's syntax tree.
pub const SYNTAX_TREE_METHOD: &str = "vlie/syntaxTree";
/// Custom request method for inspecting a document's item tree.
pub const ITEM_TREE_METHOD: &str = "vlie/itemTree";
/// Custom request method for inspecting server metrics and memory usage.
pub const METRICS_METHOD: &str = "vlie/metrics";
/// Custom request method for indexed workspace text search.
pub const TEXT_SEARCH_METHOD: &str = "vlie/textSearch";
/// Custom server-to-client request method for interactive refactoring options.
pub const INPUT_REQUEST_METHOD: &str = "vlie/inputRequest";
/// Custom notification method for build sync status updates.
pub const SYNC_STATUS_METHOD: &str = "vlie/syncStatus";

/// The methods of every custom request the server answers, as the
/// `initialize` result lists them (REQ-9958).
pub const CUSTOM_REQUESTS: [&str; 4] = [
    SYNTAX_TREE_METHOD,
    ITEM_TREE_METHOD,
    METRICS_METHOD,
    TEXT_SEARCH_METHOD,
];

/// The methods of every custom request the server sends to a client that
/// declares it, as the `initialize` result lists them.
pub const SERVER_REQUESTS: [&str; 1] = [INPUT_REQUEST_METHOD];

/// Every `workspace/executeCommand` command name the server advertises and
/// executes (`SPC-0268`, `ADR-0447`).
pub const COMMAND_NAMES: [&str; 8] = [
    "vlie.sync",
    "vlie.restart",
    "vlie.showReferences",
    "vlie.openBuildFile",
    crate::registration_features::EXPLAIN_KIND,
    "vlie.applyCodeAction",
    "vlie.refactorWithOptions",
    crate::recency::ACCEPTED,
];

/// The `executeCommandProvider` capability options advertised in `initialize`.
pub fn execute_command_options() -> ExecuteCommandOptions {
    ExecuteCommandOptions {
        commands: COMMAND_NAMES.into_iter().map(str::to_owned).collect(),
        work_done_progress_options: Default::default(),
    }
}

/// The workspace capabilities the `initialize` result advertises: folder
/// change notifications, and the file operations for Java and Kotlin files
/// and for directories.
pub fn workspace_options(advertise_will_create: bool) -> WorkspaceOptions {
    let filters = json!([
        {"pattern": {"glob": "**/*.{java,kt,kts}", "matches": "file"}},
        {"pattern": {"glob": "**/*", "matches": "folder"}}
    ]);
    let mut file_ops = serde_json::Map::from_iter([
        ("didCreate".to_owned(), json!({"filters": filters})),
        ("didRename".to_owned(), json!({"filters": filters})),
        ("didDelete".to_owned(), json!({"filters": filters})),
        ("willRename".to_owned(), json!({"filters": filters})),
        ("willDelete".to_owned(), json!({"filters": filters})),
    ]);
    if advertise_will_create {
        file_ops.insert(
            "willCreate".to_owned(),
            json!({"filters": [{"pattern": {"glob": "**/*.{java,kt,kts}", "matches": "file"}}]}),
        );
    }
    serde_json::from_value(json!({
        "workspaceFolders": {"supported": true, "changeNotifications": true},
        "fileOperations": file_ops
    }))
    .unwrap_or_default()
}

/// Version of the editor-facing custom protocol, independent of IPC.
pub const EDITOR_PROTOCOL: u32 = 13;

/// The `experimental` server capability that lists Vlie's protocol extensions.
pub fn experimental() -> Value {
    json!({"vlie": {
        "protocol": EDITOR_PROTOCOL,
        "requests": CUSTOM_REQUESTS,
        "serverRequests": SERVER_REQUESTS,
        "commands": execute_command_options().commands,
        "settings": crate::settings::SETTINGS.map(|setting| format!("vlie.{}", setting.key)),
        "initializationOptions": initialization::keys(),
        "uriSchemes": [crate::uri::LIBRARY_SCHEME],
        "notifications": [SYNC_STATUS_METHOD],
    }})
}
