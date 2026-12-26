// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A script's answers beside those of the editor and the command line, and
//! its cancellation, on the real MCP server.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use vlie_testsuite::{LspClient, McpClient, file_uri};

use crate::script_cli::{eval, run, stderr, vlie, write};

const JAVA: &str = "package p;

public class Shape {
    public int side;
    public int area(int by) { return side * by; }
    int twice() { return area(2) + this.area(side); }
}
";
const KOTLIN: &str = "package q

import p.Shape

class Square : Shape() { override fun area(by: Int) = by }
fun measure(shape: Shape) = shape.area(shape.side)
";

fn shapes() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "src/p/Shape.java", JAVA);
    write(root.path(), "src/q/use.kt", KOTLIN);
    root
}

/// REQ-0746: the diagnostics a result holds come as the objects `vlie check
/// --format json` prints, fixes included, each beside the line the text
/// format prints, and the result's own text stays what `vlie eval` prints.
#[test]
fn mcp_returns_the_diagnostics_of_a_result_as_the_command_line_prints_them() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    write(
        root.path(),
        "src/p/Bad.java",
        "package p;\n\nimport java.util.List;\n\nclass Bad {\n    int one = \"\";\n    void f() { missing(); }\n}\n",
    );
    let check = |format: &str| {
        let output = run(config.path(), root.path(), &["check", "--format", format]);
        String::from_utf8(output.stdout).unwrap()
    };
    let objects: Vec<Value> = check("json")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let has_fix = |d: &Value| d["fixes"].as_array().is_some_and(|fixes| !fixes.is_empty());
    assert!(objects.iter().any(has_fix), "{objects:?}");
    let printed = check("text");
    let lines: Vec<&str> = printed
        .lines()
        .filter(|line| !line.starts_with(' '))
        .take(objects.len())
        .collect();

    let code = "{'found': workspace.diagnostics().items}";
    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    let (method, params) = eval(json!({"script":code}));
    mcp.send(Some(1), method, params);
    let reply = mcp.receive();
    mcp.finish();
    let result = &reply["result"];
    assert_eq!(result["isError"], false, "{reply}");
    assert_eq!(result["structuredContent"]["diagnostics"], json!(objects));
    let texts: Vec<&str> = result["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|block| block["text"].as_str().unwrap())
        .collect();
    let evaluated = run(config.path(), root.path(), &["eval", code]);
    assert_eq!(
        texts[0].as_bytes(),
        evaluated.stdout,
        "{}",
        stderr(&evaluated)
    );
    assert_eq!(texts[1..], lines);
}

/// REQ-0749, REQ-0788: a cancelled call gets no reply, and the server
/// answers the next one long before the cancelled script could have ended.
/// The first request arrives while the workspace loads and the second while
/// the script analyzes it, over and over.
#[test]
fn a_cancelled_call_ends_and_the_server_answers_the_next() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    write(
        root.path(),
        ".vlie.toml",
        "[starlark]\nscript_ticks = 1000000000\nscript_deadline_seconds = 600\n",
    );
    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    let started = Instant::now();
    let (method, params) = eval(json!({"script":"workspace.files().total"}));
    mcp.send(Some(1), method, params);
    assert_eq!(mcp.receive()["result"]["content"][0]["text"], "2\n");
    let one_call = started.elapsed();

    let endless = "def run():
    for _ in range(1000000000):
        workspace.diagnostics()
        workspace.find('p.Shape#area').items[0].refs()
run()";
    for (id, delay) in [(2, Duration::ZERO), (4, one_call * 2)] {
        let (method, params) = eval(json!({"script":endless}));
        mcp.send(Some(id), method, params);
        std::thread::sleep(delay);
        let cancelled = Instant::now();
        mcp.send(None, "notifications/cancelled", json!({"requestId":id}));
        let (method, params) = eval(json!({"script":"40 + 2"}));
        mcp.send(Some(id + 1), method, params);
        let reply = mcp.receive();
        assert_eq!(reply["id"], id + 1, "{reply}");
        assert_eq!(reply["result"]["content"][0]["text"], "42\n");
        // Far below the script's ten minutes, and far above what a loaded
        // machine needs for one call.
        assert!(cancelled.elapsed() < Duration::from_secs(60));
    }
    mcp.finish();
}

/// REQ-0782: what a script reads of a declaration is what the editor shows
/// for the same place in the same workspace.
#[test]
fn a_script_and_the_language_server_give_the_same_references() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    let root = root.path().canonicalize().unwrap();
    let uri = file_uri(&root.join("src/p/Shape.java"));

    let mut server = LspClient::start(crate::vlie_command());
    server.initialize(&root, &json!(std::process::id()));
    server.send(
        &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":uri,"languageId":"java","version":1,"text":JAVA}
        }}),
    );
    let mut ask = |id: u64, method: &str, extra: Value| -> Value {
        // The server answers from what it has indexed, so ask until the
        // Kotlin file is part of it.
        for attempt in 0..600 {
            let id = id * 1000 + attempt;
            let mut params = json!({
                "textDocument":{"uri":uri}, "position":{"line":4,"character":15}
            });
            for (key, value) in extra.as_object().unwrap() {
                params[key] = value.clone();
            }
            server.send(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
            let reply = server.receive_until(|m| m["id"] == id && m.get("method").is_none());
            if reply.to_string().contains("use.kt") {
                return reply["result"].clone();
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("the server never found the Kotlin file");
    };
    let shown = |locations: &Value| -> Vec<Value> {
        let base = format!("{}/", file_uri(&root));
        let mut places: Vec<(String, u64, u64)> = locations
            .as_array()
            .unwrap()
            .iter()
            .map(|location| {
                let start = &location["range"]["start"];
                (
                    location["uri"].as_str().unwrap().replace(&base, ""),
                    start["line"].as_u64().unwrap() + 1,
                    start["character"].as_u64().unwrap() + 1,
                )
            })
            .collect();
        places.sort();
        places.iter().map(|place| json!(place)).collect()
    };
    let references = ask(
        2,
        "textDocument/references",
        json!({"context":{"includeDeclaration":false}}),
    );
    let implementations = ask(3, "textDocument/implementation", json!({}));

    let read = |list: &str| -> Vec<Value> {
        let code = format!(
            "d = workspace.find('p.Shape#area').items[0]\n[(p.path, p.line, p.column) for p in {list}]"
        );
        let output = run(config.path(), &root, &["eval", &code]);
        serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{}", stderr(&output)))
    };
    let refs = read("[r.location for r in d.refs().items]");
    assert_eq!(refs.len(), 3, "{refs:?}");
    assert_eq!(refs, shown(&references));
    assert_eq!(
        read("[i.location for i in d.impls().items if i.location.path != 'src/p/Shape.java']"),
        shown(&implementations)
            .into_iter()
            .filter(|place| place[0] != "src/p/Shape.java")
            .collect::<Vec<_>>()
    );
}

/// REQ-0668, REQ-0671: `workspace.diagnostics(overlays = [...])` in `vlie_eval`
/// checks proposed text without modifying disk, matches `vlie check --overlay`
/// diagnostics (including `text_source` provenance and explicit file scopes),
/// refuses overlays with `base`, and rejects invalid overlays with a JSON-RPC
/// `-32602` error.
#[test]
fn mcp_diagnostics_with_overlays_matches_cli_and_rejects_invalid_paths() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    write(
        root.path(),
        "src/p/Use.java",
        "package p;\n\nclass Use {\n    int n = new Shape().side;\n}\n",
    );
    write(
        root.path(),
        "src/p/Bad.java",
        "package p;\n\nclass Bad {\n    boolean b = 1;\n}\n",
    );
    let proposed = "package p;\n\npublic class Shape {\n    public boolean side = 1;\n    public int area(int by) { return by; }\n}\n";
    let proposal_file = root.path().join("proposal.txt");
    std::fs::write(&proposal_file, proposed).unwrap();

    let cli_check = |extra: &[&str], format: &str| {
        let mut args = vec![
            "check",
            "--no-sync",
            "--format",
            format,
            "--overlay",
            "src/p/Shape.java=proposal.txt",
        ];
        args.extend_from_slice(extra);
        let output = run(config.path(), root.path(), &args);
        assert_eq!(
            output.status.code(),
            Some(1),
            "stdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            stderr(&output)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    let cli_objects: Vec<Value> = cli_check(&[], "json")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|item| item.get("code").is_some())
        .collect();
    assert!(
        cli_objects.iter().any(|d| d["file"] == "src/p/Shape.java"
            && d["code"] == "J08001"
            && d["text_source"] == "overlay"),
        "{cli_objects:?}"
    );
    assert!(
        cli_objects
            .iter()
            .any(|d| d["file"] == "src/p/Use.java" && d["code"] == "J08001"),
        "{cli_objects:?}"
    );
    let cli_text = cli_check(&[], "text");
    let cli_lines: Vec<&str> = cli_text.lines().take(cli_objects.len()).collect();

    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    let script = concat!(
        "ARGS = {'text': arg.string(doc = 'Proposed text.')}\n",
        "def main(args):\n",
        "    return workspace.diagnostics(overlays = [{'path': 'src/p/Shape.java', 'text': args.text}]).items\n",
    );
    let (method, params) = eval(json!({
        "script": script,
        "args": {"text": proposed},
        "no_sync": true
    }));
    mcp.send(Some(1), method, params);
    let reply = mcp.receive();
    let result = &reply["result"];
    assert_eq!(result["isError"], false, "{reply}");
    assert_eq!(
        result["structuredContent"]["diagnostics"],
        json!(cli_objects)
    );
    let texts: Vec<&str> = result["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|block| block["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts[1..texts.len() - 1], cli_lines);
    assert_eq!(
        *texts.last().unwrap(),
        "{\"file\":\"src/p/Shape.java\",\"text_source\":\"overlay\"}\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("src/p/Shape.java")).unwrap(),
        JAVA
    );

    // Explicit `paths` selects non-dependent files too, matching `--file`, and
    // keeps compilation-level diagnostics.
    let cli_bad: Vec<Value> = cli_check(&["--file", "src/p/Bad.java"], "json")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|item| item.get("code").is_some())
        .collect();
    assert!(
        cli_bad
            .iter()
            .any(|d| d["file"] == "src/p/Bad.java" && d["code"] == "J08001"),
        "{cli_bad:?}"
    );
    let (method, params) = eval(json!({
        "script": concat!(
            "ARGS = {'text': arg.string(doc = 'Proposed text.')}\n",
            "def main(args):\n",
            "    return workspace.diagnostics(['src/p/Bad.java'], overlays = [{'path': 'src/p/Shape.java', 'text': args.text}]).items\n",
        ),
        "args": {"text": proposed},
        "no_sync": true
    }));
    mcp.send(Some(2), method, params);
    let reply = mcp.receive();
    assert_eq!(reply["result"]["isError"], false, "{reply}");
    assert_eq!(
        reply["result"]["structuredContent"]["diagnostics"],
        json!(cli_bad)
    );

    // Invalid overlays return JSON-RPC -32602 (and deliver prior print logs).
    for (id, bad_script) in [
        (
            3,
            "workspace.diagnostics(overlays = [{'path': '../outside.java', 'text': 'class A {}'}])",
        ),
        (
            4,
            "workspace.diagnostics(overlays = [{'path': 'notes.txt', 'text': 'hello'}])",
        ),
        (
            5,
            "workspace.diagnostics(overlays = [{'path': 'src/p/Shape.java'}])",
        ),
    ] {
        let (method, params) = eval(json!({"script": bad_script, "no_sync": true}));
        mcp.send(Some(id), method, params);
        let reply = mcp.receive();
        assert!(reply.get("result").is_none(), "{reply}");
        assert_eq!(reply["error"]["code"], -32602, "{reply}");
    }
    mcp.finish();
}

/// REQ-0668, REQ-0671, REQ-0767: with an attached editor holding an unsaved
/// buffer, `workspace.diagnostics(overlays = [...])` checks proposed text
/// against saved disk files, labels proposed files `overlay` and other
/// unsaved editor files `disk` (even with `disk: true`), matching
/// `vlie check --overlay`.
#[test]
fn mcp_overlays_label_editor_buffers_as_disk_and_proposals_as_overlay() {
    let home = crate::daemon::Home::new();
    let root = shapes();
    let root_path = root.path().canonicalize().unwrap();
    write(
        &root_path,
        "src/p/Use.java",
        "package p;\n\nclass Use {\n    int n = new Shape().side;\n}\n",
    );
    let proposed = "package p;\n\npublic class Shape {\n    public boolean side = 1;\n    public int area(int by) { return by; }\n}\n";

    let mut editor = LspClient::start(home.vlie());
    editor.initialize(&root_path, &json!(std::process::id()));
    let use_uri = file_uri(&root_path.join("src/p/Use.java"));
    // Unsaved editor text removes the reference to `Shape.side`.
    editor.send(&json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": {
            "textDocument": {
                "uri": use_uri,
                "languageId": "java",
                "version": 1,
                "text": "package p;\n\nclass Use {}\n"
            }
        }
    }));
    // Wait until the editor indexes the workspace.
    for attempt in 0..200 {
        let id = 100 + attempt;
        editor.send(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "textDocument/documentSymbol",
            "params": {"textDocument": {"uri": use_uri}}
        }));
        let reply = editor.receive_until(|m| m["id"] == id && m.get("method").is_none());
        if reply["result"].is_array() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let mut mcp = McpClient::start(home.vlie(), &root_path);
    let script = concat!(
        "ARGS = {'text': arg.string(doc = 'Proposed text.')}\n",
        "def main(args):\n",
        "    return workspace.diagnostics(overlays = [{'path': 'src/p/Shape.java', 'text': args.text}]).items\n",
    );
    for (id, disk) in [(1, false), (2, true)] {
        let (method, params) = eval(json!({
            "script": script,
            "args": {"text": proposed},
            "no_sync": true,
            "disk": disk
        }));
        mcp.send(Some(id), method, params);
        let reply = mcp.receive();
        let result = &reply["result"];
        assert_eq!(result["isError"], false, "{reply}");
        let diagnostics = result["structuredContent"]["diagnostics"]
            .as_array()
            .unwrap();
        assert!(
            diagnostics.iter().any(|d| d["file"] == "src/p/Shape.java"
                && d["code"] == "J08001"
                && d["text_source"] == "overlay"),
            "disk={disk}: {diagnostics:?}"
        );
        assert!(
            diagnostics.iter().any(|d| d["file"] == "src/p/Use.java"
                && d["code"] == "J08001"
                && d["text_source"] == "disk"),
            "disk={disk}: {diagnostics:?}"
        );
        let last_block = result["content"].as_array().unwrap().last().unwrap()["text"]
            .as_str()
            .unwrap();
        assert_eq!(
            last_block,
            "{\"file\":\"src/p/Shape.java\",\"text_source\":\"overlay\"}\n\
             {\"file\":\"src/p/Use.java\",\"text_source\":\"disk\"}\n",
            "disk={disk}: {last_block}"
        );
    }
    mcp.finish();
    drop(editor);
}

/// REQ-0671: `overlays` cannot be combined with `base` in `vlie_eval`, and is
/// rejected with a JSON-RPC `-32602` error.
#[test]
fn mcp_overlays_with_base_returns_json_rpc_error() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    for args in [
        &["init", "-q"][..],
        &["config", "user.email", "test@example.com"],
        &["config", "user.name", "Test"],
        &["add", "."],
        &["commit", "-m", "initial"],
    ] {
        let status = std::process::Command::new("git")
            .current_dir(root.path())
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }
    let trust = run(config.path(), root.path(), &["trust", "--grant"]);
    assert!(trust.status.success(), "{}", stderr(&trust));

    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    let (method, params) = eval(json!({
        "script": "workspace.diagnostics(overlays = [{'path': 'src/p/Shape.java', 'text': 'package p; class Shape {}'}])",
        "base": "HEAD",
        "no_sync": true
    }));
    mcp.send(Some(1), method, params);
    let reply = mcp.receive();
    assert!(reply.get("result").is_none(), "{reply}");
    assert_eq!(reply["error"]["code"], -32602, "{reply}");
    mcp.finish();
}
