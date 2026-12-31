// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The server's background lifecycle through a whole session: indexing
//! superseded by a reload, per-folder syncs, files changed on disk and
//! read-only library documents.

#![expect(
    clippy::unwrap_used,
    reason = "test code: a failed unwrap fails the test"
)]

mod document_sync;
mod extension_trust;
mod watched_files;

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream};
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

/// The client end of the pipe.
struct TestClient {
    writer: tokio::io::WriteHalf<DuplexStream>,
    reader: BufReader<tokio::io::ReadHalf<DuplexStream>>,
    /// Every message a wait passed over, in arrival order.
    skipped: Vec<Value>,
    /// Server-request methods left unanswered for the test to reply to.
    withheld: Vec<String>,
}

impl TestClient {
    async fn send(&mut self, message: Value) {
        let body = message.to_string();
        let frame = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        self.writer.write_all(frame.as_bytes()).await.unwrap();
        self.writer.flush().await.unwrap();
    }

    async fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}))
            .await;
    }

    /// The response to a request, sent again while a server change, such as
    /// the usage counts landing after indexing, interrupts it with
    /// `ContentModified` or `ServerCancelled` (SPC-0260), as an editor sends
    /// it again.
    async fn request(&mut self, id: i64, method: &str, params: Value) -> Value {
        const RETRIES: usize = 5;
        for attempt in 1.. {
            self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
                .await;
            let response = loop {
                let message = self.receive().await;
                if message.get("id") == Some(&json!(id)) && message.get("method").is_none() {
                    break message;
                }
                self.skipped.push(message);
            };
            let error = &response["error"];
            let interrupted = (error["code"] == -32801
                && error["message"] == "the project changed while the request ran")
                || error["code"] == -32802;
            if !interrupted || attempt == RETRIES {
                return response;
            }
        }
        unreachable!("the attempts end at the last")
    }

    async fn answer(&mut self, request: &Value, result: Value) {
        self.send(json!({"jsonrpc": "2.0", "id": request["id"], "result": result}))
            .await;
    }

    /// The next server-to-client request with `method`, the earliest a wait
    /// skipped first.
    async fn server_request(&mut self, method: &str) -> Value {
        let is = |m: &Value| m.get("method") == Some(&json!(method)) && m.get("id").is_some();
        if let Some(index) = self.skipped.iter().position(is) {
            return self.skipped.remove(index);
        }
        loop {
            let message = self.receive().await;
            if is(&message) {
                return message;
            }
            self.skipped.push(message);
        }
    }

    /// The next notification with `method`, the earliest a wait skipped
    /// first.
    async fn notification(&mut self, method: &str) -> Value {
        let earlier = self
            .skipped
            .iter()
            .position(|m| m.get("method") == Some(&json!(method)) && m.get("id").is_none());
        if let Some(index) = earlier {
            return self.skipped.remove(index);
        }
        loop {
            let message = self.receive().await;
            if message.get("method") == Some(&json!(method)) && message.get("id").is_none() {
                return message;
            }
            self.skipped.push(message);
        }
    }

    /// The next `publishDiagnostics` notification for `uri`, preserving any
    /// earlier notifications for other URIs in arrival order.
    async fn published_for(&mut self, uri: &str) -> Value {
        let mut other = Vec::new();
        let found = loop {
            let msg = self.notification("textDocument/publishDiagnostics").await;
            if msg["params"]["uri"] == json!(uri) {
                break msg;
            }
            other.push(msg);
        };
        self.skipped.splice(0..0, other);
        found
    }

    /// Wait until the server traces that it indexed the workspace.
    async fn indexed(&mut self) {
        self.traced("indexed").await;
    }

    /// Wait until the server traces a message that starts with `text`.
    async fn traced(&mut self, text: &str) {
        loop {
            let traced = self.notification("$/logTrace").await;
            if traced["params"]["message"]
                .as_str()
                .is_some_and(|m| m.starts_with(text))
            {
                return;
            }
        }
    }

    async fn receive(&mut self) -> Value {
        let mut length = None;
        loop {
            let mut line = String::new();
            self.reader.read_line(&mut line).await.unwrap();
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.strip_prefix("Content-Length: ") {
                length = Some(value.trim().parse::<usize>().unwrap());
            }
        }
        let mut body = vec![0; length.unwrap()];
        self.reader.read_exact(&mut body).await.unwrap();
        let message: Value = serde_json::from_slice(&body).unwrap();
        // A real client answers the server's requests, such as a progress
        // token, and a server waiting on one would stall.
        if let Some(method) = message.get("method").and_then(Value::as_str)
            && message.get("id").is_some()
            && !self.withheld.iter().any(|m| m == method)
        {
            self.answer(&message, Value::Null).await;
        }
        message
    }
}

fn start(trust_config_dir: Option<std::path::PathBuf>) -> TestClient {
    start_with(trust_config_dir, |_| {})
}

fn start_with(
    trust_config_dir: Option<std::path::PathBuf>,
    configure: impl FnOnce(&mut vlie_lsp::server::ServerState) + Send + 'static,
) -> TestClient {
    let cache = crate::workspace_cache_dir();
    let (client, server) = tokio::io::duplex(1 << 20);
    let (server_read, server_write) = tokio::io::split(server);
    // The main loop parses as edits arrive, so it runs on a thread with the
    // analysis stack, as `vlie lsp` runs it.
    std::thread::Builder::new()
        .stack_size(vlie_common::depth::stack_size())
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    let input = futures::io::BufReader::new(server_read.compat());
                    let output = server_write.compat_write();
                    vlie_lsp::serve_with(input, output, |state| {
                        crate::attach_daemon_session(state);
                        state.set_workspace_cache_dir(cache);
                        state.set_trust_config_dir(trust_config_dir);
                        configure(state);
                    })
                    .await
                })
                .unwrap()
        })
        .unwrap();
    let (client_read, client_write) = tokio::io::split(client);
    TestClient {
        writer: client_write,
        reader: BufReader::new(client_read),
        skipped: Vec::new(),
        withheld: Vec::new(),
    }
}

/// Initialize with `params` merged into the `initialize` parameters, and
/// send `initialized` without waiting for indexing.
async fn initialize(params: Value) -> TestClient {
    initialize_with_trust_dir(params, None).await
}

async fn initialize_with_trust_dir(
    params: Value,
    trust_config_dir: Option<std::path::PathBuf>,
) -> TestClient {
    initialize_configured(params, trust_config_dir, |_| {}).await
}

async fn initialize_with(
    params: Value,
    configure: impl FnOnce(&mut vlie_lsp::server::ServerState) + Send + 'static,
) -> TestClient {
    initialize_configured(params, None, configure).await
}

async fn initialize_configured(
    params: Value,
    trust_config_dir: Option<std::path::PathBuf>,
    configure: impl FnOnce(&mut vlie_lsp::server::ServerState) + Send + 'static,
) -> TestClient {
    let mut initialize = json!({"processId": null, "trace": "messages", "capabilities": {}});
    if let (Value::Object(base), Value::Object(extra)) = (&mut initialize, params) {
        base.extend(extra);
    }
    let mut client = start_with(trust_config_dir, configure);
    client.request(1, "initialize", initialize).await;
    client.notify("initialized", json!({})).await;
    client
}

#[tokio::test]
async fn dynamic_registrations_arrive_in_separate_startup_stages() {
    let workspace = tempfile::tempdir().unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let mut client = start(None);
    let dynamic = json!({"dynamicRegistration": true});
    let initialized = client
        .request(
            1,
            "initialize",
            json!({
                "processId": null, "rootUri": root.0, "trace": "messages",
                "capabilities": {"textDocument": {
                    "hover": dynamic, "signatureHelp": dynamic,
                    "documentSymbol": dynamic, "references": dynamic
                }}
            }),
        )
        .await;
    let caps = &initialized["result"]["capabilities"];
    assert!(!caps["foldingRangeProvider"].is_null());
    for name in [
        "hoverProvider",
        "signatureHelpProvider",
        "documentSymbolProvider",
        "referencesProvider",
    ] {
        assert!(caps[name].is_null(), "{caps}");
    }
    client.notify("initialized", json!({})).await;
    for expected in [
        &["textDocument/hover", "textDocument/signatureHelp"][..],
        &["textDocument/documentSymbol"],
        &["textDocument/references"],
    ] {
        let message = loop {
            let message = client.receive().await;
            if message["method"] == "client/registerCapability" {
                break message;
            }
            client.skipped.push(message);
        };
        let registrations = message["params"]["registrations"].as_array().unwrap();
        assert_eq!(
            registrations
                .iter()
                .map(|r| r["method"].as_str().unwrap())
                .collect::<Vec<_>>(),
            expected
        );
    }
    client.indexed().await;
    let metrics = client.request(2, "vlie/metrics", Value::Null).await;
    assert_eq!(
        metrics["result"]["availability"], "FullSemantic",
        "{metrics}"
    );
}

/// REQ-9826: a restart while the workspace is indexed ends the superseded
/// indexing's progress, so every progress the client began ends.
#[tokio::test]
async fn a_restart_during_indexing_ends_every_progress() {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::write(workspace.path().join("A.java"), "class A {}\n").unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let mut client = initialize(json!({
        "rootUri": root.0,
        "capabilities": {"window": {"workDoneProgress": true}}
    }))
    .await;
    // The restart reaches the server before the first indexing has its
    // progress token, so two indexings start.
    client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.restart"}),
        )
        .await;
    let mut begun = BTreeSet::new();
    let mut ended = BTreeSet::new();
    let settled = tokio::time::timeout(Duration::from_secs(60), async {
        while begun.len() < 2 || begun != ended {
            let progress = client.notification("$/progress").await;
            let token = progress["params"]["token"].to_string();
            match progress["params"]["value"]["kind"].as_str() {
                Some("begin") => {
                    begun.insert(token);
                }
                Some("end") => {
                    ended.insert(token);
                }
                _ => {}
            }
        }
    })
    .await;
    assert!(settled.is_ok(), "began {begun:?}, ended only {ended:?}");
}

/// LSP 3.18 `client/registerCapability`: a registration id names one live
/// registration, so the watchers a restart registers again replace the
/// earlier ones through an unregistration first.
#[tokio::test]
async fn a_restart_replaces_the_watchers_it_registered() {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::write(workspace.path().join("A.java"), "class A {}\n").unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let mut client = initialize(json!({
        "rootUri": root.0,
        "capabilities": {"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}}
    }))
    .await;
    let is_watchers = |m: &Value, method: &str, list: &str| {
        m.get("method") == Some(&json!(method))
            && m["params"][list]
                .as_array()
                .is_some_and(|l| l.iter().any(|r| r["id"] == "vlie:watched-files"))
    };
    let mut seen = Vec::new();
    let collected = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let message = client.receive().await;
            if is_watchers(&message, "client/registerCapability", "registrations") {
                seen.push("register");
                if seen.iter().filter(|s| **s == "register").count() == 1 {
                    client
                        .send(
                            json!({"jsonrpc": "2.0", "id": 2, "method": "workspace/executeCommand",
                            "params": {"command": "vlie.restart"}}),
                        )
                        .await;
                } else {
                    return;
                }
            } else if is_watchers(&message, "client/unregisterCapability", "unregisterations") {
                seen.push("unregister");
            }
        }
    })
    .await;
    assert!(collected.is_ok(), "{seen:?}");
    assert_eq!(seen, ["register", "unregister", "register"]);
}

/// REQ-8633: refusing unregistration leaves the old registration live.
/// Complete native coverage remains active even after another refresh.
#[tokio::test]
async fn refused_watcher_unregistration_keeps_native_coverage() {
    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path();
    let (java, _) = document_sync::write_java_kotlin_model(path);
    let source = java.join("A.java");
    let text = "class A extends Missing {}\n";
    std::fs::write(&source, text).unwrap();
    let uri = vlie_lsp::uri::from_path(&source).0;
    let root = vlie_lsp::uri::from_path(path);
    let mut client = initialize_with(
        json!({
            "rootUri": root.0,
            "capabilities": {"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}}
        }),
        |state| {
            state.set_scan_trigger(vlie_vfs::ScanTrigger::new());
        },
    )
    .await;

    let initial = tokio::time::timeout(
        Duration::from_secs(10),
        client.server_request("client/registerCapability"),
    )
    .await
    .expect("initial watch registration");
    assert_eq!(
        initial["params"]["registrations"][0]["id"],
        "vlie:watched-files"
    );
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut indexed = false;
        let mut recovered = false;
        while !indexed || !recovered {
            let trace = client.notification("$/logTrace").await;
            if let Some(message) = trace["params"]["message"].as_str() {
                indexed |= message.starts_with("indexed");
                recovered |= message.starts_with("rescan finished");
            }
        }
    })
    .await
    .expect("initial indexing and handoff recovery");
    client.skipped.clear();
    client
        .withheld
        .push("client/unregisterCapability".to_owned());

    // A baseline configuration adds a file that the existing patterns
    // don't cover. Change the configuration, then refuse the removal.
    std::fs::write(path.join("baseline.jsonl"), "").unwrap();
    let config = path.join(".vlie.toml");
    std::fs::write(&config, "[lint]\nbaseline = \"baseline.jsonl\"\n").unwrap();
    let change = json!({
        "changes": [{"uri": vlie_lsp::uri::from_path(&config).0, "type": 2}]
    });
    client
        .notify("workspace/didChangeWatchedFiles", change.clone())
        .await;
    let removal = tokio::time::timeout(
        Duration::from_secs(10),
        client.server_request("client/unregisterCapability"),
    )
    .await
    .expect("replacement watch removal");
    assert_eq!(
        removal["params"]["unregisterations"][0]["id"],
        "vlie:watched-files"
    );
    client
        .send(json!({
            "jsonrpc": "2.0",
            "id": removal["id"],
            "error": {"code": -32603, "message": "refused"}
        }))
        .await;

    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let log = client.notification("window/logMessage").await;
            if log["params"]["message"]
                .as_str()
                .is_some_and(|text| text.contains("could not unregister file watchers"))
            {
                assert_eq!(log["params"]["type"], 1);
                assert!(
                    log["params"]["message"]
                        .as_str()
                        .unwrap()
                        .contains("using native watchers")
                );
                break;
            }
        }
    })
    .await
    .expect("registration refusal is logged");

    // Refreshing coverage cannot reuse the still-confirmed identifier
    // after its removal was refused. The native watcher supplies changes.
    client
        .notify("workspace/didChangeWatchedFiles", change)
        .await;
    tokio::time::timeout(Duration::from_secs(10), client.traced("rescan finished"))
        .await
        .expect("native fallback recovery");
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": text}}),
        )
        .await;
    let initial = document_sync::publish_for(&mut client, &uri, "missing Java dependency").await;
    assert!(!codes(&initial).is_empty(), "{initial}");
    std::fs::write(java.join("Missing.java"), "class Missing {}\n").unwrap();
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if codes(&client.published_for(&uri).await).is_empty() {
                break;
            }
        }
    })
    .await
    .expect("native watcher must deliver the source after removal refusal");
    let metrics = client.request(52, "vlie/metrics", Value::Null).await;
    assert!(metrics.get("error").is_none(), "{metrics}");
    assert!(!client.skipped.iter().any(|message| matches!(
        message["method"].as_str(),
        Some("client/registerCapability" | "client/unregisterCapability")
    )));
}

/// REQ-9824: `vlie.sync` with no document syncs every folder, and each
/// folder's result counts, a failure included.
#[tokio::test]
async fn a_sync_of_every_folder_reports_each_folder() {
    let workspace = tempfile::tempdir().unwrap();
    let folders = ["one", "two"].map(|name| workspace.path().join(name));
    // A folder with no build makes its sync fail at once, which the server
    // reports per folder.
    for folder in &folders {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("A.java"), "class A {}\n").unwrap();
    }
    let listed: Vec<Value> = folders
        .iter()
        .map(|folder| json!({"uri": vlie_lsp::uri::from_path(folder).0, "name": "f"}))
        .collect();
    let mut client = initialize(json!({
        "workspaceFolders": listed,
        "initializationOptions": {"trusted": true}
    }))
    .await;
    client.indexed().await;
    client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.sync"}),
        )
        .await;
    let mut reported = BTreeSet::new();
    let both = tokio::time::timeout(Duration::from_secs(120), async {
        while reported.len() < 2 {
            let logged = client.notification("window/logMessage").await;
            let message = logged["params"]["message"].as_str().unwrap_or_default();
            for folder in &folders {
                if message.starts_with(&format!("project sync of {}", folder.display())) {
                    reported.insert(folder.clone());
                }
            }
        }
    })
    .await;
    assert!(both.is_ok(), "reported only {reported:?}");
}

/// REQ-0756, REQ-0757: an untrusted workspace (both when `initializationOptions.trusted`
/// is `false` and when it is omitted for a root not in `trust.toml`) refuses `vlie.sync`
/// without executing the workspace's build wrapper.
#[cfg(unix)]
#[tokio::test]
async fn an_untrusted_workspace_refuses_vlie_sync_without_running_a_build() {
    for init_opts in [Some(json!({"trusted": false})), None] {
        let trust_dir = tempfile::tempdir().unwrap();
        let workspace = tempfile::Builder::new()
            .prefix("vlie ws ")
            .tempdir()
            .unwrap();
        let root = workspace.path();
        let marker = root.join("wrapper-ran.marker");
        std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
        std::fs::write(root.join("build.gradle.kts"), "plugins { java }\n").unwrap();
        vlie_test_support::write_executable(
            root.join("gradlew"),
            format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        )
        .unwrap();

        let mut params = json!({"rootUri": vlie_lsp::uri::from_path(root).0});
        // An editor's own distrust overrides the trust list, so only the
        // editor can lift it.
        let remedy = if init_opts.is_some() {
            "trust the folder in your editor, then sync again".to_owned()
        } else {
            format!(
                "to trust it, pass this directory to 'vlie trust --grant': {}",
                root.display()
            )
        };
        if let Some(opts) = init_opts {
            params["initializationOptions"] = opts;
        }
        let mut client =
            initialize_with_trust_dir(params, Some(trust_dir.path().to_path_buf())).await;
        client.indexed().await;
        client
            .request(
                2,
                "workspace/executeCommand",
                json!({"command": "vlie.sync"}),
            )
            .await;

        let logged = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let message = client.notification("window/logMessage").await;
                if message["params"]["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("this workspace isn't trusted"))
                {
                    return message;
                }
            }
        })
        .await
        .expect("untrusted vlie.sync must log the trust refusal");
        let text = logged["params"]["message"].as_str().unwrap();
        assert!(
            text.ends_with(&format!("Gradle build won't run; {remedy}")),
            "{text}"
        );
        assert!(
            !marker.exists(),
            "untrusted LSP vlie.sync must never execute gradlew"
        );
    }
}

/// REQ-0756, REQ-0758: when an editor such as Neovim sends no
/// `initializationOptions.trusted`, `vlie.sync` falls back to the per-user
/// `trust.toml` list and runs the build once the workspace root is listed there.
#[cfg(unix)]
#[tokio::test]
async fn a_workspace_in_trust_toml_runs_vlie_sync_when_trusted_option_is_omitted() {
    let trust_dir = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let marker = root.join("wrapper-ran.marker");

    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    std::fs::write(root.join("build.gradle.kts"), "plugins { java }\n").unwrap();
    let model = serde_json::json!({
        "version": 2,
        "build_system": "gradle",
        "modules": [{
            "id": ":app",
            "path": ".",
            "source_roots": [{
                "path": ".",
                "kind": "source",
                "language": "java",
                "generated": false
            }]
        }]
    })
    .to_string();
    vlie_test_support::write_executable(
        root.join("gradlew"),
        format!(
            "#!/bin/sh\n\
             case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             touch '{}'\n\
             mkdir -p .vlie\n\
             printf '%s' '{model}' > .vlie/sync-output.json\n",
            marker.display()
        ),
    )
    .unwrap();

    vlie_project::trust_workspace_in(root, Some(trust_dir.path())).unwrap();

    let mut client = initialize_with_trust_dir(
        json!({"rootUri": vlie_lsp::uri::from_path(root).0}),
        Some(trust_dir.path().to_path_buf()),
    )
    .await;
    client.indexed().await;

    client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.sync"}),
        )
        .await;

    // A successful `vlie.sync` reloads and re-indexes the workspace.
    tokio::time::timeout(Duration::from_secs(30), client.indexed())
        .await
        .expect("trusted per-user-list vlie.sync must complete and re-index");
    assert!(
        marker.exists(),
        "per-user trust.toml entry must allow vlie.sync when initializationOptions.trusted is omitted"
    );
    assert!(root.join(".vlie/project.json").is_file());
}

/// The codes in a published diagnostics notification.
fn codes(published: &Value) -> Vec<String> {
    published["params"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["code"].as_str().map(str::to_owned))
        .collect()
}

/// REQ-8800: a file deleted on disk republishes the open documents to a
/// push client, as a created or changed one does.
#[tokio::test]
async fn a_file_deleted_on_disk_republishes_the_open_documents() {
    let workspace = tempfile::tempdir().unwrap();
    // A project model, because a bare folder reports no unresolved name.
    std::fs::create_dir_all(workspace.path().join(".vlie")).unwrap();
    let model = json!({"version": 2,
        "model_features": vlie_project::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
        "dependencies": []
    }]});
    std::fs::write(
        workspace.path().join(".vlie/project.json"),
        model.to_string(),
    )
    .unwrap();
    let a = workspace.path().join("A.java");
    let b = workspace.path().join("B.java");
    let a_text = "class A extends B {}\n";
    std::fs::write(&a, a_text).unwrap();
    std::fs::write(&b, "class B {}\n").unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let a_uri = vlie_lsp::uri::from_path(&a).0;
    let mut client = initialize(json!({"rootUri": root.0})).await;
    client.indexed().await;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": a_uri, "languageId": "java", "version": 1, "text": a_text}}),
        )
        .await;
    let first = client.notification("textDocument/publishDiagnostics").await;
    assert_eq!(first["params"]["uri"], json!(a_uri));
    assert_eq!(codes(&first), Vec::<String>::new(), "{first}");

    std::fs::remove_file(&b).unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": vlie_lsp::uri::from_path(&b).0, "type": 3}]}),
        )
        .await;
    let republished = tokio::time::timeout(
        Duration::from_secs(10),
        client.notification("textDocument/publishDiagnostics"),
    )
    .await
    .expect("the deletion republishes the open document");
    assert_eq!(republished["params"]["uri"], json!(a_uri));
    assert!(!codes(&republished).is_empty(), "{republished}");
}

/// #801, SPC-0140: a client that registers no file watchers still has the
/// server see a file deleted on disk, through the server's own watcher;
/// one that registers watchers gets no second report of the same change,
/// because the server then starts none.
#[tokio::test]
async fn the_server_watches_the_disk_for_a_client_that_cant() {
    for registers in [false, true] {
        let workspace = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(workspace.path().join(".vlie")).unwrap();
        let model = json!({"version": 2,
            "model_features": vlie_project::MODEL_FEATURES,
            "build_files": {},
            "modules": [{
            "id": ":app", "path": ".",
            "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
            "dependencies": []
        }]});
        std::fs::write(
            workspace.path().join(".vlie/project.json"),
            model.to_string(),
        )
        .unwrap();
        let a = workspace.path().join("A.java");
        let b = workspace.path().join("B.java");
        let a_text = "class A extends B {}\n";
        std::fs::write(&a, a_text).unwrap();
        std::fs::write(&b, "class B {}\n").unwrap();
        let root = vlie_lsp::uri::from_path(workspace.path());
        let a_uri = vlie_lsp::uri::from_path(&a).0;
        let capabilities = if registers {
            json!({"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}})
        } else {
            json!({})
        };
        let mut client = initialize(json!({"rootUri": root.0, "capabilities": capabilities})).await;
        client.indexed().await;
        client
            .notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": a_uri, "languageId": "java", "version": 1, "text": a_text}}),
            )
            .await;
        let first = client.notification("textDocument/publishDiagnostics").await;
        assert_eq!(codes(&first), Vec::<String>::new(), "{first}");

        std::fs::remove_file(&b).unwrap();
        let republished = tokio::time::timeout(
            Duration::from_secs(if registers { 4 } else { 15 }),
            client.notification("textDocument/publishDiagnostics"),
        )
        .await;
        if registers {
            assert!(
                republished.is_err(),
                "a client's own watchers and the server's both saw the change: {republished:?}"
            );
        } else {
            let republished = republished.expect("the server's watcher saw the deletion");
            assert!(!codes(&republished).is_empty(), "{republished}");
        }
    }
}

/// An open document keeps the editor's text when its directory is deleted
/// on disk, also when the workspace is reached through a symbolic link and
/// the server knows the file by its canonical path.
#[cfg(unix)]
#[tokio::test]
async fn an_open_document_under_a_deleted_directory_keeps_its_text() {
    let base = tempfile::tempdir().unwrap();
    let real = base.path().join("real");
    let workspace = base.path().join("link");
    std::fs::create_dir_all(real.join(".vlie")).unwrap();
    std::os::unix::fs::symlink(&real, &workspace).unwrap();
    let model = json!({"version": 2,
        "model_features": vlie_project::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
        "dependencies": []
    }]});
    std::fs::write(workspace.join(".vlie/project.json"), model.to_string()).unwrap();
    let lib = workspace.join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    let b = lib.join("B.java");
    let b_text = "package lib;\npublic class B { int kept; }\n";
    std::fs::write(&b, b_text).unwrap();
    let root = vlie_lsp::uri::from_path(&workspace);
    let b_uri = vlie_lsp::uri::from_path(&b).0;
    let mut client = initialize(json!({"rootUri": root.0})).await;
    client.indexed().await;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": b_uri, "languageId": "java", "version": 1, "text": b_text}}),
        )
        .await;
    client.notification("textDocument/publishDiagnostics").await;

    std::fs::remove_dir_all(&lib).unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": vlie_lsp::uri::from_path(&lib).0, "type": 3}]}),
        )
        .await;
    let symbols = client
        .request(
            20,
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": b_uri}}),
        )
        .await;
    let text = symbols["result"].to_string();
    assert!(
        text.contains("kept"),
        "the open document lost its text: {symbols}"
    );
}

/// BUG-0940: a watcher reports a deleted or created directory as one event
/// for the directory, and every source under it leaves or joins the
/// workspace.
#[tokio::test]
async fn a_directory_deleted_and_created_on_disk_reaches_the_workspace() {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(workspace.path().join(".vlie")).unwrap();
    let model = json!({"version": 2,
        "model_features": vlie_project::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
        "dependencies": []
    }]});
    std::fs::write(
        workspace.path().join(".vlie/project.json"),
        model.to_string(),
    )
    .unwrap();
    let lib = workspace.path().join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    let b_text = "package lib;\npublic class B {}\n";
    std::fs::write(lib.join("B.java"), b_text).unwrap();
    let a = workspace.path().join("A.java");
    let a_text = "import lib.B;\nclass A extends B {}\n";
    std::fs::write(&a, a_text).unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let a_uri = vlie_lsp::uri::from_path(&a).0;
    let lib_uri = vlie_lsp::uri::from_path(&lib).0;
    let mut client = initialize(json!({"rootUri": root.0})).await;
    client.indexed().await;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": a_uri, "languageId": "java", "version": 1, "text": a_text}}),
        )
        .await;
    let first = client.notification("textDocument/publishDiagnostics").await;
    assert_eq!(codes(&first), Vec::<String>::new(), "{first}");

    std::fs::remove_dir_all(&lib).unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": lib_uri, "type": 3}]}),
        )
        .await;
    let gone = tokio::time::timeout(
        Duration::from_secs(10),
        client.notification("textDocument/publishDiagnostics"),
    )
    .await
    .expect("deleting the directory republishes the open document");
    assert!(!codes(&gone).is_empty(), "{gone}");

    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("B.java"), b_text).unwrap();
    client
        .notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes": [{"uri": lib_uri, "type": 1}]}),
        )
        .await;
    let back = tokio::time::timeout(
        Duration::from_secs(10),
        client.notification("textDocument/publishDiagnostics"),
    )
    .await
    .expect("creating the directory republishes the open document");
    assert_eq!(codes(&back), Vec::<String>::new(), "{back}");
}

/// SPC-0280: typing in a read-only library document edits nothing. A
/// machine without a JDK has no `String` to open.
#[tokio::test]
async fn on_type_formatting_edits_no_library_document() {
    if vlie_stubs::detect_jdk().path().is_none() {
        return;
    }
    let workspace = tempfile::tempdir().unwrap();
    let a = workspace.path().join("A.java");
    let a_text = "class A { String s; }\n";
    std::fs::write(&a, a_text).unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let a_uri = vlie_lsp::uri::from_path(&a).0;
    let mut client = initialize(json!({
        "rootUri": root.0,
        "capabilities": {"workspace": {"textDocumentContent": {}}}
    }))
    .await;
    client.indexed().await;
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": a_uri, "languageId": "java", "version": 1, "text": a_text}}),
        )
        .await;
    let at = a_text.find("String").unwrap();
    let found = client
        .request(
            2,
            "textDocument/definition",
            json!({"textDocument": {"uri": a_uri}, "position": {"line": 0, "character": at}}),
        )
        .await;
    let target = found["result"][0]["uri"]
        .as_str()
        .unwrap_or_else(|| panic!("{found}"))
        .to_owned();
    assert!(target.starts_with("vlie-lib:///"), "{target}");
    let content = client
        .request(3, "workspace/textDocumentContent", json!({"uri": target}))
        .await;
    let text = content["result"]["text"].as_str().unwrap_or_default();
    // The line after the class's opening brace, which a workspace file
    // would indent by one tab.
    let header = text
        .find("class String")
        .unwrap_or_else(|| panic!("{text}"));
    let brace = header + text[header..].find('{').unwrap();
    let line = text[..brace].matches('\n').count() + 1;
    let formatted = client
        .request(
            4,
            "textDocument/onTypeFormatting",
            json!({
                "textDocument": {"uri": target},
                "position": {"line": line, "character": 0},
                "ch": "\n",
                "options": {"tabSize": 4, "insertSpaces": false}
            }),
        )
        .await;
    assert!(formatted.get("error").is_none(), "{formatted}");
    assert_eq!(formatted["result"], Value::Null, "{formatted}");
}

/// REQ-1095, REQ-8259: even when the client declares dynamic watcher
/// registration (so the server's native watcher is off) and sends no
/// `workspace/didChangeWatchedFiles`, one background scanner pass finds an
/// unreported new file, and one more finds an unreported edit that kept the
/// file's modification time, and each republishes the open dependent's
/// diagnostics. Each pass runs only when the test triggers it, so the
/// diagnostics prove that Salsa took the change in that pass.
#[tokio::test]
async fn the_background_scanner_delivers_unreported_disk_changes_to_salsa() {
    let workspace = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(workspace.path().join(".vlie")).unwrap();
    let model = json!({"version": 2,
        "model_features": vlie_project::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
        "dependencies": []
    }]});
    std::fs::write(
        workspace.path().join(".vlie/project.json"),
        model.to_string(),
    )
    .unwrap();
    let a = workspace.path().join("A.java");
    let b = workspace.path().join("B.java");
    let a_text = "class A {\n  void f() { B.ok(); }\n}\n";
    std::fs::write(&a, a_text).unwrap();

    let root = vlie_lsp::uri::from_path(workspace.path());
    let a_uri = vlie_lsp::uri::from_path(&a).0;
    let trigger = vlie_vfs::ScanTrigger::new();
    let mut client = initialize_with(
        json!({
            "rootUri": root.0,
            "capabilities": {"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}}
        }),
        {
            let trigger = trigger.clone();
            move |state| {
                state.set_scan_trigger(trigger);
                state.set_scanner_walk_every_n_cycles(1);
                state.set_disk_debouncer(vlie_vfs::Debouncer::new(
                    Duration::from_millis(20),
                    50,
                    Duration::from_millis(100),
                    Duration::from_millis(200),
                ));
            }
        },
    )
    .await;
    client.indexed().await;

    // Open A.java before B.java exists: unresolved B must be reported.
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": a_uri, "languageId": "java", "version": 1, "text": a_text}}),
        )
        .await;
    let initial = client.notification("textDocument/publishDiagnostics").await;
    assert_eq!(initial["params"]["uri"], json!(a_uri));
    assert!(
        !codes(&initial).is_empty(),
        "missing B.java should produce diagnostics: {initial}"
    );

    // 1. Create B.java on disk without sending didChangeWatchedFiles. One
    //    pass's discovery walk finds it and clears A.java's diagnostics.
    std::fs::write(&b, "class B { static void ok() {} }\n").unwrap();
    assert!(trigger.scan_now(), "the scanner runs");
    let cleared = tokio::time::timeout(
        Duration::from_secs(60),
        client.notification("textDocument/publishDiagnostics"),
    )
    .await
    .expect("one scanner pass must deliver newly created B.java");
    assert_eq!(cleared["params"]["uri"], json!(a_uri));
    assert_eq!(codes(&cleared), Vec::<String>::new(), "{cleared}");

    // 2. Edit B.java on disk and put its modification time back, without
    //    sending didChangeWatchedFiles. One pass compares its content and
    //    republishes A.java's diagnostics.
    let mtime = std::fs::metadata(&b).unwrap().modified().unwrap();
    std::fs::write(&b, "class B {}\n").unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&b)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    assert!(trigger.scan_now(), "the scanner runs");
    let broken = tokio::time::timeout(
        Duration::from_secs(60),
        client.notification("textDocument/publishDiagnostics"),
    )
    .await
    .expect("one scanner pass must deliver the edited B.java");
    assert_eq!(broken["params"]["uri"], json!(a_uri));
    assert!(
        !codes(&broken).is_empty(),
        "removed B.ok() must produce diagnostics in A.java: {broken}"
    );
}

/// REQ-6951: `vlie.captureBuildDiagnostics` set to `false` reaches the sync
/// `vlie.sync` runs, which publishes its model, replaces an earlier capture
/// with a record that says capture is off, and says so in the client's log
/// at `Info`, not as a warning.
#[cfg(unix)]
#[tokio::test]
async fn the_capture_setting_reaches_the_sync_and_its_log() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    std::fs::write(root.join("build.gradle.kts"), "plugins { java }\n").unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/captured.json"),
        r#"{"version": 1, "compilations": [{"diagnostics": [
            {"key": "compiler.err.proc.messager", "kind": "ERROR", "message": "old"}]}]}"#,
    )
    .unwrap();
    let model = r#"{"version":2,"build_system":"gradle","modules":[{"id":":app","path":".","source_roots":[{"path":".","kind":"source","language":"java","generated":false}]}]}"#;
    vlie_test_support::write_executable(
        root.join("gradlew"),
        format!(
            "#!/bin/sh\n\
             case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             mkdir -p .vlie\n\
             printf '%s' '{model}' > .vlie/sync-output.json\n"
        ),
    )
    .unwrap();

    let mut client = initialize(json!({
        "rootUri": vlie_lsp::uri::from_path(root).0,
        "initializationOptions": {"trusted": true}
    }))
    .await;
    client.indexed().await;
    client
        .notify(
            "workspace/didChangeConfiguration",
            json!({"settings": {"vlie": {"captureBuildDiagnostics": false}}}),
        )
        .await;
    client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.sync"}),
        )
        .await;

    let said = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let logged = client.notification("window/logMessage").await;
            let message = logged["params"]["message"].as_str().unwrap_or_default();
            if message.contains("capture is off") {
                return logged["params"]["type"].clone();
            }
        }
    })
    .await
    .expect("the sync must say capture is off");
    assert_eq!(said, json!(3), "an Info message, not a warning");
    let captured = std::fs::read_to_string(root.join(".vlie/captured.json")).unwrap();
    let captured: Value = serde_json::from_str(&captured).unwrap();
    assert_eq!(captured["disabled"], true, "{captured}");
    assert!(root.join(".vlie/project.json").is_file());
}

fn write_working_set_model(root: &std::path::Path, modules: &[(&str, &str)], working_set: &[&str]) {
    let module_entries: Vec<Value> = modules
        .iter()
        .map(|(id, src)| {
            json!({
                "id": id,
                "source_roots": [{"path": src, "kind": "source", "language": "java"}]
            })
        })
        .collect();
    let model: vlie_project::ProjectConfig = serde_json::from_value(json!({
        "version": 4,
        "model_features": vlie_project::MODEL_FEATURES,
        "build_files": {},
        "build_system": "gradle",
        "working_set": working_set,
        "modules": module_entries,
    }))
    .unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        serde_json::to_string_pretty(&model).unwrap(),
    )
    .unwrap();
}

/// REQ-9907: `vlie/metrics` reports `workingSet` as `[]` when unrestricted,
/// reports active patterns after initialize, and updates them after a reload
/// that changes `working_set`.
#[tokio::test]
async fn vlie_metrics_reports_working_set_after_initialize_and_reload() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    std::fs::create_dir_all(root.join("core/src")).unwrap();
    std::fs::create_dir_all(root.join("web/src")).unwrap();
    std::fs::write(root.join("core/src/Core.java"), "class Core {}\n").unwrap();
    std::fs::write(root.join("web/src/Web.java"), "class Web {}\n").unwrap();

    // Start unrestricted (no project.json).
    let mut client = initialize(json!({
        "rootUri": vlie_lsp::uri::from_path(root).0,
    }))
    .await;
    client.indexed().await;
    let metrics = client.request(2, "vlie/metrics", Value::Null).await;
    assert_eq!(metrics["result"]["workingSet"], json!([]), "{metrics}");

    // Configure a working set and reload via `vlie.restart`.
    write_working_set_model(
        root,
        &[(":core", "core/src"), (":web", "web/src")],
        &[":core"],
    );
    client
        .request(
            3,
            "workspace/executeCommand",
            json!({"command": "vlie.restart"}),
        )
        .await;
    client.indexed().await;
    let metrics = client.request(4, "vlie/metrics", Value::Null).await;
    assert_eq!(
        metrics["result"]["workingSet"],
        json!([":core"]),
        "{metrics}"
    );

    // Change the working set and reload again.
    write_working_set_model(
        root,
        &[(":core", "core/src"), (":web", "web/src")],
        &[":web", ":core:*"],
    );
    client
        .request(
            5,
            "workspace/executeCommand",
            json!({"command": "vlie.restart"}),
        )
        .await;
    client.indexed().await;
    let metrics = client.request(6, "vlie/metrics", Value::Null).await;
    assert_eq!(
        metrics["result"]["workingSet"],
        json!([":web", ":core:*"]),
        "{metrics}"
    );

    // Clear the working set back to unrestricted and reload.
    write_working_set_model(root, &[(":core", "core/src"), (":web", "web/src")], &[]);
    client
        .request(
            7,
            "workspace/executeCommand",
            json!({"command": "vlie.restart"}),
        )
        .await;
    client.indexed().await;
    let metrics = client.request(8, "vlie/metrics", Value::Null).await;
    assert_eq!(metrics["result"]["workingSet"], json!([]), "{metrics}");
}

/// REQ-9907: two workspace roots keep their own working-set patterns in
/// workspace-folder order and update when workspace folders change.
#[tokio::test]
async fn vlie_metrics_keeps_two_roots_working_sets_in_folder_order() {
    let tmp = tempfile::tempdir().unwrap();
    let first = tmp.path().join("first");
    let second = tmp.path().join("second");
    std::fs::create_dir_all(first.join("app/src")).unwrap();
    std::fs::create_dir_all(second.join("app/src")).unwrap();
    std::fs::write(first.join("app/src/First.java"), "class First {}\n").unwrap();
    std::fs::write(second.join("app/src/Second.java"), "class Second {}\n").unwrap();

    write_working_set_model(&first, &[(":app", "app/src")], &[":app"]);
    write_working_set_model(&second, &[(":app", "app/src")], &[":other:*"]);

    let first_uri = vlie_lsp::uri::from_path(&first).0;
    let second_uri = vlie_lsp::uri::from_path(&second).0;
    let mut client = initialize(json!({
        "workspaceFolders": [
            {"uri": first_uri, "name": "first"},
            {"uri": second_uri, "name": "second"},
        ],
    }))
    .await;
    client.indexed().await;

    let metrics = client.request(2, "vlie/metrics", Value::Null).await;
    assert_eq!(
        metrics["result"]["workingSet"],
        json!([":app", ":other:*"]),
        "{metrics}"
    );

    // Removing the first folder drops its patterns and keeps the second's.
    client
        .notify(
            "workspace/didChangeWorkspaceFolders",
            json!({
                "event": {
                    "added": [],
                    "removed": [{"uri": first_uri, "name": "first"}],
                }
            }),
        )
        .await;
    client.indexed().await;
    let metrics = client.request(3, "vlie/metrics", Value::Null).await;
    assert_eq!(
        metrics["result"]["workingSet"],
        json!([":other:*"]),
        "{metrics}"
    );
}

/// Held registration and removal replies must not stall a restart. A late
/// registration acknowledgment is removed before the current one is sent.
#[tokio::test]
async fn watch_coverage_superseded_registration_is_removed() {
    let workspace = tempfile::tempdir().unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path());
    let mut client = start(None);
    client.withheld.extend([
        "client/registerCapability".to_owned(),
        "client/unregisterCapability".to_owned(),
    ]);
    client.request(1, "initialize", json!({
        "processId": null, "rootUri": root.0, "trace": "messages",
        "capabilities": {"window": {"workDoneProgress": true}, "workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}}
    })).await;
    client.notify("initialized", json!({})).await;
    let first = tokio::time::timeout(
        Duration::from_secs(60),
        client.server_request("client/registerCapability"),
    )
    .await
    .unwrap();
    client
        .skipped
        .retain(|message| message["method"] != "window/workDoneProgress/create");
    client
        .request(
            2,
            "workspace/executeCommand",
            json!({"command": "vlie.restart"}),
        )
        .await;
    tokio::time::timeout(
        Duration::from_secs(60),
        client.server_request("window/workDoneProgress/create"),
    )
    .await
    .unwrap();
    client.answer(&first, Value::Null).await;
    let removal = tokio::time::timeout(
        Duration::from_secs(60),
        client.server_request("client/unregisterCapability"),
    )
    .await
    .unwrap();
    assert_eq!(
        removal["params"]["unregisterations"][0]["id"],
        first["params"]["registrations"][0]["id"]
    );
    client.answer(&removal, Value::Null).await;
    let next = tokio::time::timeout(
        Duration::from_secs(60),
        client.server_request("client/registerCapability"),
    )
    .await
    .unwrap();
    client.answer(&next, Value::Null).await;
}

/// An installation refused by the client leaves native source coverage.
#[tokio::test]
async fn watch_coverage_refused_registration_keeps_native_sources() {
    let workspace = tempfile::tempdir().unwrap();
    let (java, _) = document_sync::write_java_kotlin_model(workspace.path());
    let path = java.join("Use.java");
    let text = "class Use extends Missing {}";
    std::fs::write(&path, text).unwrap();
    let uri = vlie_lsp::uri::from_path(&path).0;
    let mut client = start_with(None, |state| {
        state.set_scan_trigger(vlie_vfs::ScanTrigger::new());
    });
    client.withheld.push("client/registerCapability".to_owned());
    client.request(1, "initialize", json!({
        "processId": null, "rootUri": vlie_lsp::uri::from_path(workspace.path()).0,
        "trace": "messages", "capabilities": {"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}}
    })).await;
    client.notify("initialized", json!({})).await;
    let request = client.server_request("client/registerCapability").await;
    client.send(json!({"jsonrpc": "2.0", "id": request["id"], "error": {"code": -32603, "message": "refused"}})).await;
    tokio::time::timeout(Duration::from_secs(60), async {
        let mut indexed = false;
        let mut rescanned = false;
        while !indexed || !rescanned {
            let trace = client.notification("$/logTrace").await;
            if let Some(message) = trace["params"]["message"].as_str() {
                indexed |= message.starts_with("indexed");
                rescanned |= message.starts_with("rescan finished");
            }
        }
    })
    .await
    .unwrap();
    client
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": text}}),
        )
        .await;
    let initial = document_sync::publish_for(&mut client, &uri, "missing Java dependency").await;
    assert!(!codes(&initial).is_empty(), "{initial}");
    std::fs::write(java.join("Missing.java"), "class Missing {}").unwrap();
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if codes(&client.published_for(&uri).await).is_empty() {
                break;
            }
        }
    })
    .await
    .expect("native watcher must deliver the Java source after registration refusal");
}

/// A shared writer rehomes its disk sources when the connection holding
/// a registration request disconnects. The surviving client needs no
/// watched-file notifications to see subsequent Kotlin source changes.
#[tokio::test]
async fn watch_coverage_disconnect_rehomes_shared_workspace() {
    use vlie_lsp::session::{SessionEndpoint, WorkspaceActor};

    let workspace = tempfile::tempdir().unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path()).0;
    let (_, kotlin) = document_sync::write_java_kotlin_model(workspace.path());
    let path = kotlin.join("Use.kt");
    let text = "class Use : Missing()\n";
    std::fs::write(&path, text).unwrap();
    let uri = vlie_lsp::uri::from_path(&path).0;
    let actor = WorkspaceActor::new().unwrap();
    let attach = |actor: std::sync::Arc<WorkspaceActor>| {
        move |state: &mut vlie_lsp::server::ServerState| {
            state.set_scan_trigger(vlie_vfs::ScanTrigger::new());
            let endpoint = SessionEndpoint::new(move |endpoint, _, _| {
                endpoint.set_actor(actor.clone());
                Ok(())
            });
            endpoint.attach(state);
        }
    };
    let mut first = start_with(None, attach(actor.clone()));
    first.withheld.push("client/registerCapability".to_owned());
    first.request(1, "initialize", json!({
        "processId": null, "rootUri": root, "trace": "messages",
        "capabilities": {"workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}}
    })).await;
    first.notify("initialized", json!({})).await;
    tokio::time::timeout(
        Duration::from_secs(60),
        first.server_request("client/registerCapability"),
    )
    .await
    .unwrap();
    let mut second = initialize_with(json!({"rootUri": root}), attach(actor)).await;
    // The request is a barrier after initialized, so both clients have
    // joined the actor before the watching connection leaves.
    let metrics = second.request(2, "vlie/metrics", Value::Null).await;
    assert!(metrics.get("error").is_none(), "{metrics}");
    drop(first);
    tokio::time::timeout(Duration::from_secs(60), second.indexed())
        .await
        .unwrap();
    second
        .notify(
            "textDocument/didOpen",
            json!({"textDocument": {
                "uri": uri, "languageId": "kotlin", "version": 1, "text": text
            }}),
        )
        .await;
    let initial =
        document_sync::publish_for(&mut second, &uri, "missing Kotlin dependency after rehome")
            .await;
    assert!(!codes(&initial).is_empty(), "{initial}");
    std::fs::write(kotlin.join("Missing.kt"), "open class Missing\n").unwrap();
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if codes(&second.published_for(&uri).await).is_empty() {
                break;
            }
        }
    })
    .await
    .expect("native watcher must deliver the Kotlin source after rehome");
}

/// Valid shutdown before the startup notification must complete for a
/// fresh workspace, and still flush a previously started shared writer.
#[tokio::test]
async fn review_shutdown_before_initialized_and_on_started_shared_workspace() {
    use std::sync::Arc;
    use vlie_lsp::session::{SessionEndpoint, WorkspaceActor};

    let (mut client, exited) = super::session::start();
    let reply = client
        .request(
            1,
            "initialize",
            json!({
                "processId": null, "rootUri": null, "capabilities": {}
            }),
        )
        .await;
    assert!(reply.get("result").is_some(), "{reply}");
    assert_eq!(
        client.request(2, "shutdown", Value::Null).await,
        json!({
            "jsonrpc": "2.0", "id": 2, "result": null
        })
    );
    client.notify("exit", Value::Null).await;
    assert_eq!(exited.await.unwrap(), 0);

    let workspace = tempfile::tempdir().unwrap();
    let root = vlie_lsp::uri::from_path(workspace.path()).0;
    let actor = WorkspaceActor::new().unwrap();
    let attach = |actor: Arc<WorkspaceActor>| {
        move |state: &mut vlie_lsp::server::ServerState| {
            let endpoint = SessionEndpoint::new(move |endpoint, _, _| {
                endpoint.set_actor(actor.clone());
                Ok(())
            });
            endpoint.attach(state);
        }
    };
    let params = json!({"processId": null, "rootUri": root, "capabilities": {}});
    let (mut started, started_exit) = super::session::start_configured(None, attach(actor.clone()));
    let reply = started.request(1, "initialize", params.clone()).await;
    assert!(reply.get("result").is_some(), "{reply}");
    // The test client's initialized helper waits for indexing when a root
    // is supplied, so the shared workspace has started before the join.
    started.notify("initialized", json!({})).await;

    let (mut joined, joined_exit) = super::session::start_configured(None, attach(actor));
    let reply = joined.request(1, "initialize", params).await;
    assert!(reply.get("result").is_some(), "{reply}");
    assert_eq!(
        joined.request(2, "shutdown", Value::Null).await,
        json!({
            "jsonrpc": "2.0", "id": 2, "result": null
        })
    );
    joined.notify("exit", Value::Null).await;
    assert_eq!(joined_exit.await.unwrap(), 0);

    assert_eq!(
        started.request(2, "shutdown", Value::Null).await,
        json!({
            "jsonrpc": "2.0", "id": 2, "result": null
        })
    );
    started.notify("exit", Value::Null).await;
    assert_eq!(started_exit.await.unwrap(), 0);
}
