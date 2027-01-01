// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CLI, LSP, and MCP training scenarios executed by `pgo-train`.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::{Map, Value, json};

use super::sources::{Source, first_per_language};
use super::{Scenario, TIMEOUT, TrainError, Trainer};
use crate::release::file_uri;
use crate::release::server::{Framing, JsonRpcServer};

/// LSP `RequestFailed`. To a rename it is an answer, which took the server's
/// work; to anything else it says that there is none, as before indexing ends.
const REQUEST_FAILED: i64 = -32803;

/// Sends a request that trains the engine. It fails on an error reply, which
/// trains nothing, except the refusal of a target that can't be renamed.
pub(super) fn ask(server: &mut JsonRpcServer, method: &str, params: &Value) -> Result<()> {
    let reply = server.request(method, params)?;
    let refused = matches!(method, "textDocument/prepareRename" | "textDocument/rename")
        && reply["error"]["code"].as_i64() == Some(REQUEST_FAILED);
    ensure!(
        reply.get("result").is_some() || refused,
        "{method}: {reply}"
    );
    Ok(())
}

fn mcp_meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
    })
}

impl Trainer {
    /// A whole check, the check after an edit, and questions.
    pub(super) fn cli(
        &self,
        root: &Path,
        files: &[Source],
        cache: &Path,
    ) -> std::result::Result<(), TrainError> {
        let env = self.env(Scenario::Cli, cache)?;
        let root_os = root.as_os_str();
        self.command(
            &env,
            [
                OsStr::new("check"),
                OsStr::new("--all"),
                OsStr::new("--project"),
                root_os,
                OsStr::new("--no-sync"),
            ],
            &[0, 1],
        )?;
        if self.bolt {
            return Ok(());
        }

        // Each command is a process that opens the project again, so one file
        // of each language and one name in it are enough.
        let selected_files = first_per_language(files);
        let scratch = tempfile::tempdir().context("creating edit scratch directory")?;
        for source in &selected_files {
            let ext = source
                .path
                .extension()
                .map(|e| format!(".{}", e.to_string_lossy()))
                .unwrap_or_default();
            let edited = scratch.path().join(format!("edited{ext}"));
            fs::write(&edited, format!("{}\n// An edit.\n", source.text))?;
            let mut overlay = OsString::from(source.path.as_os_str());
            overlay.push("=");
            overlay.push(edited.as_os_str());
            self.command(
                &env,
                [
                    OsStr::new("check"),
                    source.path.as_os_str(),
                    OsStr::new("--project"),
                    root_os,
                    OsStr::new("--no-sync"),
                    OsStr::new("--overlay"),
                    overlay.as_os_str(),
                ],
                &[0, 1],
            )?;
        }
        drop(scratch);

        for source in &selected_files {
            self.command(
                &env,
                [
                    OsStr::new("fmt"),
                    OsStr::new("--check"),
                    OsStr::new("--no-cache"),
                    source.path.as_os_str(),
                ],
                &[0, 1],
            )?;
            self.command(
                &env,
                [
                    OsStr::new("outline"),
                    source.path.as_os_str(),
                    OsStr::new("--root"),
                    root_os,
                    OsStr::new("--no-sync"),
                ],
                &[0, 1],
            )?;
            for (position, word) in source.words(1) {
                let at = format!(
                    "{}:{}:{}",
                    source.path.display(),
                    position.line + 1,
                    position.character + 1
                );
                // 2 and 3 are targets it can't resolve or find, valid answers.
                for question in ["def", "refs", "hover"] {
                    self.command(
                        &env,
                        [
                            OsStr::new(question),
                            OsStr::new(&at),
                            OsStr::new("--root"),
                            root_os,
                            OsStr::new("--no-sync"),
                        ],
                        &[0, 1, 2, 3],
                    )?;
                }
                self.command(
                    &env,
                    [
                        OsStr::new("symbols"),
                        OsStr::new(&word),
                        OsStr::new("--root"),
                        root_os,
                        OsStr::new("--no-sync"),
                    ],
                    &[0, 1, 2, 3],
                )?;
            }
        }
        Ok(())
    }

    /// An editor session: open, read, type, look around, change.
    pub(super) fn lsp(
        &self,
        root: &Path,
        files: &[Source],
        cache: &Path,
    ) -> std::result::Result<(), TrainError> {
        let env = self.env(Scenario::Lsp, cache)?;
        let mut server = JsonRpcServer::spawn(
            self.binary.as_os_str(),
            ["--oneshot", "lsp"],
            &env,
            Framing::ContentLength,
            TIMEOUT,
        )?;
        let root_uri = file_uri(root)?;
        let root_name = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into(),
        );
        let reply = server.request(
            "initialize",
            &json!({
                "processId": Value::Null,
                "trace": "messages",
                "rootUri": root_uri,
                "workspaceFolders": [{ "uri": root_uri, "name": root_name }],
                "capabilities": {
                    "workspace": { "configuration": true },
                    "textDocument": {
                        "diagnostic": {},
                        "codeAction": {
                            "codeActionLiteralSupport": {
                                "codeActionKind": {
                                    "valueSet": ["quickfix", "source", "refactor"]
                                }
                            }
                        },
                        "codeLens": { "resolveSupport": { "properties": ["command"] } },
                        "semanticTokens": {
                            "requests": { "full": { "delta": true }, "range": true },
                            "tokenTypes": [],
                            "tokenModifiers": [],
                            "formats": ["relative"]
                        }
                    }
                }
            }),
        )?;
        if reply.get("result").is_none() {
            return Err(TrainError::Failure(anyhow!("initialize: {reply}")));
        }
        server.notify("initialized", json!({}))?;
        server.wait_for("indexed")?;

        for source in files {
            let uri = file_uri(&source.path)?;
            let document = json!({ "uri": uri });
            server.notify(
                "textDocument/didOpen",
                json!({
                    "textDocument": {
                        "uri": uri,
                        "languageId": source.language,
                        "version": 1,
                        "text": source.text,
                    }
                }),
            )?;
            let reply = server.request(
                "textDocument/diagnostic",
                &json!({ "textDocument": document }),
            )?;
            if reply.get("result").is_none() {
                return Err(TrainError::Failure(anyhow!(
                    "diagnostics of {}: {reply}",
                    source.name
                )));
            }
            Self::read(&mut server, source, &document)?;
            Self::type_edits(&mut server, source, &document)?;
        }
        for source in files {
            let uri = file_uri(&source.path)?;
            server.notify(
                "textDocument/didClose",
                json!({ "textDocument": { "uri": uri } }),
            )?;
        }
        ask(&mut server, "shutdown", &Value::Null)?;
        server.notify("exit", Value::Null)?;
        server.finish()?;
        self.collect()
    }

    /// What an editor asks of a file it shows, then what a reader asks.
    fn read(server: &mut JsonRpcServer, source: &Source, document: &Value) -> Result<()> {
        let whole = json!({
            "start": { "line": 0, "character": 0 },
            "end": { "line": source.lines.len(), "character": 0 }
        });
        for method in [
            "documentSymbol",
            "foldingRange",
            "semanticTokens/full",
            "codeLens",
        ] {
            ask(
                server,
                &format!("textDocument/{method}"),
                &json!({ "textDocument": document }),
            )?;
        }
        ask(
            server,
            "textDocument/inlayHint",
            &json!({ "textDocument": document, "range": whole }),
        )?;
        ask(
            server,
            "textDocument/formatting",
            &json!({
                "textDocument": document,
                "options": { "tabSize": 4, "insertSpaces": true }
            }),
        )?;
        for (position, word) in source.words(4) {
            let pos = position.to_json();
            let at = json!({ "textDocument": document, "position": pos });
            for method in [
                "hover",
                "definition",
                "typeDefinition",
                "implementation",
                "documentHighlight",
                "signatureHelp",
                "prepareRename",
            ] {
                ask(server, &format!("textDocument/{method}"), &at)?;
            }
            ask(
                server,
                "textDocument/references",
                &json!({
                    "textDocument": document,
                    "position": pos,
                    "context": { "includeDeclaration": true }
                }),
            )?;
            ask(
                server,
                "textDocument/codeAction",
                &json!({
                    "textDocument": document,
                    "range": { "start": pos, "end": pos },
                    "context": { "diagnostics": [] }
                }),
            )?;
            ask(server, "workspace/symbol", &json!({ "query": word }))?;
            ask(
                server,
                "textDocument/rename",
                &json!({
                    "textDocument": document,
                    "position": pos,
                    "newName": format!("{word}Renamed")
                }),
            )?;
        }
        Ok(())
    }

    /// Types a member access one key at a time, completes it, erases it.
    fn type_edits(server: &mut JsonRpcServer, source: &Source, document: &Value) -> Result<()> {
        let mut version: i64 = 1;
        for (position, word) in source.words(2) {
            let line = position.line;
            let prefix: String = word.chars().take(3).collect();
            let typed = format!("{prefix}.");
            let typed_len = typed.chars().count();
            for (key, ch) in typed.chars().enumerate() {
                version += 1;
                let at = json!({ "line": line, "character": key });
                server.notify(
                    "textDocument/didChange",
                    json!({
                        "textDocument": { "uri": document["uri"], "version": version },
                        "contentChanges": [{
                            "range": { "start": at, "end": at },
                            "text": ch.to_string()
                        }]
                    }),
                )?;
                ask(
                    server,
                    "textDocument/completion",
                    &json!({
                        "textDocument": document,
                        "position": { "line": line, "character": key + 1 }
                    }),
                )?;
            }
            ask(
                server,
                "textDocument/diagnostic",
                &json!({ "textDocument": document }),
            )?;
            version += 1;
            server.notify(
                "textDocument/didChange",
                json!({
                    "textDocument": { "uri": document["uri"], "version": version },
                    "contentChanges": [{
                        "range": {
                            "start": { "line": line, "character": 0 },
                            "end": { "line": line, "character": typed_len }
                        },
                        "text": ""
                    }]
                }),
            )?;
            ask(
                server,
                "textDocument/diagnostic",
                &json!({ "textDocument": document }),
            )?;
        }
        Ok(())
    }

    /// An agent's session: Starlark scripts that read, then dry runs.
    pub(super) fn mcp(
        &self,
        root: &Path,
        files: &[Source],
        cache: &Path,
    ) -> std::result::Result<(), TrainError> {
        let env = self.env(Scenario::Mcp, cache)?;
        let mut server = JsonRpcServer::spawn(
            self.binary.as_os_str(),
            [
                OsStr::new("--oneshot"),
                OsStr::new("mcp"),
                OsStr::new("--root"),
                root.as_os_str(),
            ],
            &env,
            Framing::NewlineDelimited,
            TIMEOUT,
        )?;

        let scripts_dir = self.repo_root.join("tools/pgo-scripts");
        let meta = mcp_meta();
        let mut evaluate = |name: &str, needed: bool, values: &[(&str, Value)]| -> Result<()> {
            let script_path = scripts_dir.join(format!("{name}.star"));
            let script = fs::read_to_string(&script_path)
                .with_context(|| format!("reading {}", script_path.display()))?;
            let mut full_script = String::new();
            for (key, value) in values {
                let encoded = serde_json::to_string(value)?;
                full_script.push_str(key);
                full_script.push_str(" = ");
                full_script.push_str(&encoded);
                full_script.push('\n');
            }
            full_script.push_str(&script);

            let mut arguments = Map::new();
            arguments.insert("script".to_owned(), Value::String(full_script));
            arguments.insert("no_sync".to_owned(), Value::Bool(true));
            if matches!(name, "rename" | "signature") {
                arguments.insert("mode".to_owned(), Value::String("dry_run".to_owned()));
                arguments.insert("allow_dirty".to_owned(), Value::Bool(true));
            }
            let reply = server.request(
                "tools/call",
                &json!({
                    "name": "vlie_eval",
                    "arguments": Value::Object(arguments),
                    "_meta": meta,
                }),
            )?;
            let result = reply.get("result");
            let failed = result.is_none_or(|result| result["isError"] == true);
            // A script that ran and failed is an answer where none is needed;
            // a call the server didn't take is not.
            if failed && (needed || result.is_none()) {
                let rendered = serde_json::to_string(&reply)?;
                let truncated: String = rendered.chars().take(2000).collect();
                bail!("{name}.star: {truncated}");
            }
            Ok(())
        };

        evaluate("overview", true, &[])?;
        // A question about relations reads the whole project and each dry run
        // checks it again, so one file of each language is enough.
        for source in first_per_language(files) {
            let rel = source
                .path
                .strip_prefix(root)
                .unwrap_or(&source.path)
                .to_string_lossy()
                .replace('\\', "/");
            evaluate("relations", true, &[("path", json!(rel))])?;
            evaluate("diagnostics", true, &[("path", json!(rel))])?;
            // Some targets can't be renamed, as an override of a library
            // method, and that refusal is an answer too.
            evaluate(
                "rename",
                false,
                &[("path", json!(rel)), ("index", json!(0))],
            )?;
            if source.language == "java" {
                evaluate(
                    "signature",
                    false,
                    &[("path", json!(rel)), ("index", json!(0))],
                )?;
            }
        }
        server.finish()?;
        self.collect()
    }
}
