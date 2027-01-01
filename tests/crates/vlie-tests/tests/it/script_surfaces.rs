// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A script's answers beside those of the editor and the command line, and
//! its cancellation, on the real MCP server.

use std::time::Duration;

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
    let has_fix = |d: &Value| {
        d["codeActions"]
            .as_array()
            .is_some_and(|fixes| !fixes.is_empty())
    };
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
    assert_eq!(texts[1..texts.len() - 1], lines);
    let structured_copy: Value = serde_json::from_str(texts.last().unwrap()).unwrap();
    assert_eq!(structured_copy, result["structuredContent"]);
}

/// REQ-0749, REQ-0788: cancellation before or during a script leaves
/// no reply for that request, and the next semantic call on the same
/// workspace answers. The daemon reports when the script holds its snapshot.
#[test]
fn a_cancelled_call_ends_and_the_server_answers_the_next() {
    let home = crate::daemon::Home::new();
    let root = shapes();
    write(
        root.path(),
        ".vlie.toml",
        "[starlark]\nscript_ticks = 1000000000\nscript_deadline_seconds = 600\n",
    );
    let mut mcp = McpClient::start(home.vlie(), root.path());
    let (method, params) = eval(json!({"script":"workspace.files().total"}));
    mcp.send(Some(1), method, params);
    assert_eq!(mcp.receive()["result"]["content"][0]["text"], "2\n");

    let endless = "def run():
    for _ in range(1000000000):
        workspace.diagnostics()
        workspace.find('p.Shape#area').items[0].refs()
run()";
    for (id, await_snapshot) in [(2, false), (4, true)] {
        let started = || home.log().matches("a script reads").count();
        let before = started();
        let (method, params) = eval(json!({"script":endless}));
        mcp.send(Some(id), method, params);
        if await_snapshot {
            crate::daemon::eventually("the script holds its workspace snapshot", || {
                started() > before
            });
        }
        mcp.send(None, "notifications/cancelled", json!({"requestId":id}));
        // A semantic call needs the same workspace admission that the
        // cancelled call held, and the cancelled ID must never answer.
        let (method, params) = eval(json!({"script":"workspace.files().total + 40"}));
        mcp.send(Some(id + 1), method, params);
        let reply = mcp.receive();
        assert_eq!(reply["id"], id + 1, "{reply}");
        assert_eq!(reply["result"]["content"][0]["text"], "42\n");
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
    assert_eq!(texts.len(), cli_lines.len() + 3, "{reply}");
    let script_value: Value = serde_json::from_str(texts[0]).unwrap();
    assert_eq!(script_value, result["structuredContent"]["result"]);
    assert_eq!(texts[1..texts.len() - 2], cli_lines);
    let structured_copy: Value = serde_json::from_str(texts[texts.len() - 2]).unwrap();
    assert_eq!(structured_copy, result["structuredContent"]);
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
        let content = result["content"].as_array().unwrap();
        assert_eq!(
            content.len(),
            diagnostics.len() + 3,
            "disk={disk}: {result}"
        );
        let script_value: Value =
            serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(script_value, result["structuredContent"]["result"]);
        let structured_copy: Value =
            serde_json::from_str(content[content.len() - 2]["text"].as_str().unwrap()).unwrap();
        assert_eq!(structured_copy, result["structuredContent"], "disk={disk}");
        let last_block = content.last().unwrap()["text"].as_str().unwrap();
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

#[test]
fn mcp_transaction_preview_and_cli_are_equal_and_leave_files_untouched() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    let script = "tx.rename_symbol('p.Shape#side', 'length')\n42";
    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    let preview = mcp.eval(&json!({"script":script,"mode":"dry_run","no_sync":true}));
    assert_eq!(preview["isError"], false, "{preview}");
    let transaction = &preview["structuredContent"]["tx"];
    assert_eq!(transaction["status"], "dry_run", "{preview}");
    assert!(transaction["diff"].as_str().unwrap().contains("length"));
    let output = run(
        config.path(),
        root.path(),
        &[
            "eval",
            "--mode",
            "dry-run",
            "--format",
            "json",
            "--no-sync",
            script,
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let cli: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(cli["tx"], *transaction);
    assert_eq!(cli["result"], preview["structuredContent"]["result"]);
    assert_eq!(cli["ok"], preview["structuredContent"]["ok"]);
    assert_eq!(
        preview["content"][0]["text"].as_str().unwrap().as_bytes(),
        output.stdout
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("src/p/Shape.java")).unwrap(),
        JAVA
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("src/q/use.kt")).unwrap(),
        KOTLIN
    );
    mcp.finish();
}

#[test]
fn mcp_transaction_read_only_refuses_every_call() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    let calls = [
        "replace('src/p/Shape.java', 0, 0, '')",
        "replace_lines('src/p/Shape.java', 1, 2, '')",
        "insert('src/p/Shape.java', 0, '')",
        "delete('src/p/Shape.java', 0, 0)",
        "create_file('New.java', 'class New {}')",
        "delete_file('src/p/Shape.java')",
        "rename_file('src/p/Shape.java', 'New.java')",
        "rename_symbol('p.Shape', 'New')",
        "apply_code_action('missing')",
        "format(['src/p/Shape.java'])",
        "organize_imports(['src/p/Shape.java'])",
        "check()",
    ];
    for call in calls {
        let result = mcp.eval(&json!({"script":format!("tx.{call}"), "no_sync":true}));
        assert_eq!(result["isError"], true, "{call}: {result}");
        assert!(result.to_string().contains("read_only"), "{call}: {result}");
    }
    assert_eq!(
        std::fs::read_to_string(root.path().join("src/p/Shape.java")).unwrap(),
        JAVA
    );
    mcp.finish();
}

#[test]
fn mcp_transaction_commit_requires_trust_and_applies_mixed_edits() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    let kotlin = KOTLIN.replace(
        "import p.Shape",
        "import p.Shape\nimport java.util.List\nimport java.util.ArrayList",
    );
    write(root.path(), "src/q/use.kt", &kotlin);
    let script = "tx.rename_symbol('p.Shape#side', 'length')\ntx.organize_imports(['src/p/Shape.java','src/q/use.kt'])\n42";
    let arguments = json!({"script":script,"mode":"commit","allow_dirty":true,"no_sync":true});
    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    mcp.send(
        Some(1),
        "tools/call",
        json!({"name":"vlie_eval","arguments":arguments}),
    );
    let refused = mcp.receive();
    assert_eq!(refused["error"]["code"], -32010, "{refused}");
    mcp.finish();
    assert_eq!(
        std::fs::read_to_string(root.path().join("src/p/Shape.java")).unwrap(),
        JAVA
    );
    let trusted = run(config.path(), root.path(), &["trust", "--grant"]);
    assert!(trusted.status.success(), "{}", stderr(&trusted));
    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    let committed = mcp.eval(&arguments);
    assert_eq!(
        committed["structuredContent"]["tx"]["status"], "committed",
        "{committed}"
    );
    assert!(
        std::fs::read_to_string(root.path().join("src/p/Shape.java"))
            .unwrap()
            .contains("int length")
    );
    let kotlin = std::fs::read_to_string(root.path().join("src/q/use.kt")).unwrap();
    assert!(kotlin.contains("shape.length"), "{kotlin}");
    assert!(
        kotlin.find("import java.util.ArrayList").unwrap()
            < kotlin.find("import java.util.List").unwrap(),
        "{kotlin}"
    );
    mcp.finish();
}

#[cfg(unix)]
#[test]
fn mcp_transaction_refuses_paths_outside_root_and_bounds_the_diff() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("outside")).unwrap();
    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    for script in [
        "tx.create_file('../Escape.java', 'class Escape {}')",
        "tx.create_file('outside/Escape.java', 'class Escape {}')",
    ] {
        let answer = mcp.eval(&json!({"script":script,"mode":"dry_run","no_sync":true}));
        assert_eq!(answer["isError"], true, "{answer}");
        assert!(answer.to_string().contains("outside"), "{answer}");
    }
    let script = "tx.create_file('Huge.java', '// ' + 'é' * 1000 + '\\nclass Huge {}')";
    let answer =
        mcp.eval(&json!({"script":script,"mode":"dry_run","max_output_bytes":400,"no_sync":true}));
    assert!(answer.to_string().len() <= 400, "{answer}");
    assert_eq!(
        answer["structuredContent"]["tx"]["status"], "dry_run",
        "{answer}"
    );
    assert_eq!(answer["structuredContent"]["truncated"], true, "{answer}");
    assert!(!root.path().join("Huge.java").exists());
    mcp.finish();
}

#[test]
fn mcp_transaction_applies_a_stable_fix_identifier() {
    let config = tempfile::tempdir().unwrap();
    let root = crate::smoke::import_fix_project("");
    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    let answer = mcp.eval(
        &json!({"script":"tx.apply_code_action('add-import:p.Single')", "mode":"dry_run", "no_sync":true}),
    );
    assert_eq!(
        answer["structuredContent"]["tx"]["status"], "dry_run",
        "{answer}"
    );
    assert!(
        answer["structuredContent"]["tx"]["diff"]
            .as_str()
            .unwrap()
            .contains("+import p.Single;"),
        "{answer}"
    );
    assert!(
        !std::fs::read_to_string(root.path().join("A.java"))
            .unwrap()
            .contains("import p.Single")
    );
    mcp.finish();
}

/// A fix offered through two compilation views is one physical edit and
/// can be combined with a text edit to the declaring file.
#[test]
fn mcp_transaction_applies_a_fix_to_a_shared_source() {
    let config = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let path = "app/commonMain/Use.kt";
    let source = "package q\n\nfun use(value: Single) = value\n";
    write(root.path(), path, source);
    write(
        root.path(),
        "app/commonMain/Single.kt",
        "package p\nclass Single\n",
    );
    write(
        root.path(),
        "app/jvmMain/Platform.kt",
        "package platform\nclass Platform\n",
    );
    let model = json!({
        "version": 3,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "module_edges_complete": true,
        "modules": [{
            "id": "app",
            "source_roots": [
                {"path":"app/commonMain","kind":"source","language":"kotlin"},
                {"path":"app/jvmMain","kind":"source","language":"kotlin"}
            ],
            "compilations": [
                {"name":"commonMain","target_platform":"common",
                 "source_roots":["app/commonMain"],"scopes":["commonMain"],"classpath":[]},
                {"name":"jvmMain","target_platform":"jvm",
                 "source_roots":["app/jvmMain"],"scopes":["jvmMain"],
                 "kmp_depends_on":["commonMain"],"classpath":[]}
            ]
        }]
    });
    write(root.path(), ".vlie/project.json", &model.to_string());
    let script = format!(
        "tx.apply_code_action('add-import:p.Single')\ntx.insert('{path}', {}, '// staged\\n')",
        source.len()
    );
    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    let result = mcp.eval(&json!({"script":script,"mode":"dry_run","no_sync":true}));
    let tx = &result["structuredContent"]["tx"];
    assert_eq!(tx["status"], "dry_run", "{result}");
    assert_eq!(tx["files_changed"], 1, "{result}");
    let diff = tx["diff"].as_str().unwrap();
    assert!(diff.contains("+import p.Single"), "{diff}");
    assert!(diff.contains("+// staged"), "{diff}");
    assert_eq!(
        std::fs::read_to_string(root.path().join(path)).unwrap(),
        source
    );
    mcp.finish();
}

#[test]
fn cli_transaction_refuses_base_for_both_staging_modes() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    for mode in ["dry-run", "commit"] {
        let output = run(
            config.path(),
            root.path(),
            &["eval", "--mode", mode, "--base", "HEAD", "42"],
        );
        assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
        assert!(
            stderr(&output).contains("base is read_only"),
            "{}",
            stderr(&output)
        );
    }
}

#[test]
fn cli_transaction_plain_preview_and_bounded_json() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    let script = "tx.insert('src/p/Shape.java', 0, '// staged\\n')\n42";
    let output = run(
        config.path(),
        root.path(),
        &["eval", "--mode", "dry-run", "--no-sync", script],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let plain = String::from_utf8(output.stdout).unwrap();
    assert!(plain.starts_with("42\ndry_run\n"), "{plain}");
    assert!(plain.contains("+// staged"), "{plain}");

    let script = "tx.create_file('Huge.java', '// ' + 'é' * 1000 + '\\nclass Huge {}')";
    let output = run(
        config.path(),
        root.path(),
        &[
            "eval",
            "--mode",
            "dry-run",
            "--no-sync",
            "--format",
            "json",
            "--max-output-bytes",
            "400",
            script,
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(output.stdout.len() <= 400, "{:?}", output.stdout);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["tx"]["status"], "dry_run", "{value}");
    assert_eq!(value["truncated"], true, "{value}");
    assert!(!root.path().join("Huge.java").exists());
    assert_eq!(
        std::fs::read_to_string(root.path().join("src/p/Shape.java")).unwrap(),
        JAVA
    );
}

#[test]
fn cli_transaction_refuses_dirty_file_and_keeps_result_on_stdout() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .current_dir(root.path())
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {}", stderr(&output));
    };
    git(&["init"]);
    git(&["add", "src"]);
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-m",
        "Initial sources",
    ]);
    let path = "src/p/Shape.java";
    let dirty = format!("// local change\n{JAVA}");
    write(root.path(), path, &dirty);
    assert!(
        run(config.path(), root.path(), &["trust", "--grant"])
            .status
            .success()
    );

    let script = "tx.insert('src/p/Shape.java', 0, '// staged\\n')\n42";
    let output = run(
        config.path(),
        root.path(),
        &[
            "eval",
            "--mode",
            "commit",
            "--no-sync",
            "--format",
            "json",
            script,
        ],
    );
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["ok"], false, "{result}");
    assert_eq!(result["result"], 42, "{result}");
    assert_eq!(result["tx"]["status"], "refused", "{result}");
    assert!(
        result["tx"]["error"]
            .as_str()
            .unwrap()
            .contains("dirty file"),
        "{result}"
    );

    let output = run(
        config.path(),
        root.path(),
        &["eval", "--mode", "commit", "--no-sync", script],
    );
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("dirty file"),
        "{}",
        stderr(&output)
    );
    let plain = String::from_utf8(output.stdout).unwrap();
    assert!(plain.starts_with("42\nrefused\n"), "{plain}");
    assert_eq!(
        std::fs::read_to_string(root.path().join(path)).unwrap(),
        dirty
    );
}

#[test]
fn mcp_transaction_cli_commit_uses_the_same_writer() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    let script = "tx.rename_symbol('p.Shape#side', 'length')";
    let args = [
        "eval",
        "--mode",
        "commit",
        "--allow-dirty",
        "--no-sync",
        "--format",
        "json",
        script,
    ];
    let refused = run(config.path(), root.path(), &args);
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("is not trusted"),
        "{}",
        stderr(&refused)
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("src/p/Shape.java")).unwrap(),
        JAVA
    );
    assert!(
        run(config.path(), root.path(), &["trust", "--grant"])
            .status
            .success()
    );
    let committed = run(config.path(), root.path(), &args);
    assert!(committed.status.success(), "{}", stderr(&committed));
    let value: Value = serde_json::from_slice(&committed.stdout).unwrap();
    assert_eq!(value["tx"]["status"], "committed", "{value}");
    assert!(
        std::fs::read_to_string(root.path().join("src/p/Shape.java"))
            .unwrap()
            .contains("int length")
    );
    assert!(
        std::fs::read_to_string(root.path().join("src/q/use.kt"))
            .unwrap()
            .contains("shape.length")
    );
}

/// REQ-6221, REQ-0668: a staging preview carries its edit diff alongside
/// the diagnostics and provenance of an explicit proposed-source check.
#[test]
fn mcp_transaction_preview_keeps_overlay_diagnostics_and_provenance() {
    let config = tempfile::tempdir().unwrap();
    let root = shapes();
    let proposed = "package p; public class Shape { public boolean side = 1; public int area(int by) { return by; } }";
    let script = concat!(
        "ARGS = {'text': arg.string(doc = 'Proposed text.')}\n",
        "def main(args):\n",
        "    tx.insert('src/p/Shape.java', 0, '// staged\\n')\n",
        "    return workspace.diagnostics(overlays = [{'path': 'src/p/Shape.java', 'text': args.text}]).items\n",
    );
    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    let result = mcp.eval(&json!({
        "script": script, "args": {"text": proposed}, "mode": "dry_run", "no_sync": true
    }));
    assert_eq!(result["isError"], false, "{result}");
    let structured = &result["structuredContent"];
    assert_eq!(structured["tx"]["status"], "dry_run", "{result}");
    let diff = structured["tx"]["diff"].as_str().unwrap();
    assert!(diff.contains("+// staged"), "{diff}");
    assert!(
        structured["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diagnostic| {
                diagnostic["file"] == "src/p/Shape.java"
                    && diagnostic["code"] == "J08001"
                    && diagnostic["text_source"] == "overlay"
            }),
        "{result}"
    );
    let provenance = result["content"].as_array().unwrap().last().unwrap()["text"]
        .as_str()
        .unwrap();
    assert!(
        provenance.contains(r#""text_source":"overlay""#),
        "{provenance}"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("src/p/Shape.java")).unwrap(),
        JAVA
    );
    mcp.finish();
}

/// REQ-6221: staging a rename that swaps two names gets `rolled_back` under
/// `verify = "no_new_errors"`, with both introduced errors in CLI JSON shape
/// and zero disk writes, through both `vlie eval` without a daemon and
/// in-process `vlie mcp`.
#[test]
fn eval_and_mcp_no_new_errors_rolls_back_name_swap_with_both_errors() {
    let config = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let pair = "package p;\n\npublic class Pair {\n    public int first = 1;\n    public boolean second = true;\n}\n";
    let use_java = "package p;\n\nclass Use {\n    int a = new Pair().first;\n    boolean b = new Pair().second;\n}\n";
    write(root.path(), "src/p/Pair.java", pair);
    write(root.path(), "src/p/Use.java", use_java);
    assert!(
        run(config.path(), root.path(), &["trust", "--grant"])
            .status
            .success()
    );

    let first_start = pair.find("first").unwrap();
    let second_start = pair.find("second").unwrap();
    let script = format!(
        "tx.replace('src/p/Pair.java', {first_start}, {}, 'second')\n\
         tx.replace('src/p/Pair.java', {second_start}, {}, 'first')\n\
         'swapped'",
        first_start + "first".len(),
        second_start + "second".len(),
    );

    // 1. `vlie eval` without a daemon (`commit` + `dry-run` under `no_new_errors`).
    for mode in ["dry-run", "commit"] {
        let mut args = vec![
            "eval",
            "--mode",
            mode,
            "--verify",
            "no_new_errors",
            "--no-sync",
            "--format",
            "json",
        ];
        if mode == "commit" {
            args.push("--allow-dirty");
        }
        args.push(&script);
        let output = run(config.path(), root.path(), &args);
        assert_eq!(
            output.status.code(),
            Some(2),
            "mode={mode}: {}",
            stderr(&output)
        );
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(value["ok"], false, "mode={mode}: {value}");
        assert_eq!(value["result"], "swapped", "mode={mode}: {value}");
        assert_eq!(value["tx"]["status"], "rolled_back", "mode={mode}: {value}");
        assert_eq!(value["tx"]["files_changed"], 1, "mode={mode}: {value}");
        let delta = &value["tx"]["diagnostics_delta"];
        assert_eq!(delta["fixed"], 0, "mode={mode}: {value}");
        let introduced = delta["introduced"].as_array().unwrap();
        assert_eq!(introduced.len(), 2, "mode={mode}: {introduced:?}");
        for diag in introduced {
            assert_eq!(diag["file"], "src/p/Use.java", "{diag}");
            assert_eq!(diag["severity"], "error", "{diag}");
            assert!(diag["code"].is_string(), "{diag}");
            assert!(diag["message"].is_string(), "{diag}");
            assert!(diag["range"]["start"]["line"].is_u64(), "{diag}");
            assert!(diag["codeActions"].is_array(), "{diag}");
        }
        assert_eq!(
            std::fs::read_to_string(root.path().join("src/p/Pair.java")).unwrap(),
            pair
        );
        assert_eq!(
            std::fs::read_to_string(root.path().join("src/p/Use.java")).unwrap(),
            use_java
        );
    }

    // 2. In-process `vlie mcp` (`commit` under `no_new_errors`).
    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    let answer = mcp.eval(&json!({
        "script": script,
        "mode": "commit",
        "verify": "no_new_errors",
        "allow_dirty": true,
        "no_sync": true
    }));
    assert_eq!(answer["isError"], true, "{answer}");
    let structured = &answer["structuredContent"];
    assert_eq!(structured["ok"], false, "{answer}");
    assert_eq!(structured["tx"]["status"], "rolled_back", "{answer}");
    assert_eq!(
        structured["tx"]["diagnostics_delta"]["fixed"], 0,
        "{answer}"
    );
    let introduced = structured["tx"]["diagnostics_delta"]["introduced"]
        .as_array()
        .unwrap();
    assert_eq!(introduced.len(), 2, "{introduced:?}");
    for diag in introduced {
        assert_eq!(diag["file"], "src/p/Use.java", "{diag}");
        assert_eq!(diag["severity"], "error", "{diag}");
        assert!(diag["range"]["start"]["line"].is_u64(), "{diag}");
        assert!(diag["codeActions"].is_array(), "{diag}");
    }
    assert_eq!(
        std::fs::read_to_string(root.path().join("src/p/Pair.java")).unwrap(),
        pair
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("src/p/Use.java")).unwrap(),
        use_java
    );
    mcp.finish();
}

/// REQ-6221, REQ-0668: staging an import fix and calling `tx.check` (and `ws`
/// reads) sees the diagnostic gone while the file on disk stays unchanged,
/// through both `vlie eval` without a daemon and in-process `vlie mcp`.
#[test]
fn eval_and_mcp_staged_import_fix_and_tx_check_see_diagnostic_gone() {
    let config = tempfile::tempdir().unwrap();
    let root = crate::smoke::import_fix_project("");
    let original = std::fs::read_to_string(root.path().join("A.java")).unwrap();
    assert!(!original.contains("import p.Single"));
    assert!(
        run(config.path(), root.path(), &["trust", "--grant"])
            .status
            .success()
    );

    let script = concat!(
        "before = len([d for d in ws.diagnostics(['A.java']).items if d.file == 'A.java'])\n",
        "tx.apply_code_action('add-import:p.Single')\n",
        "check_scoped = len([d for d in tx.check(['A.java']).items if d.file == 'A.java'])\n",
        "check_default = len([d for d in tx.check().items if d.file == 'A.java'])\n",
        "ws_after = len([d for d in ws.diagnostics(['A.java']).items if d.file == 'A.java'])\n",
        "file_after = len(ws.file('A.java').diagnostics())\n",
        "{'before': before, 'check_scoped': check_scoped, 'check_default': check_default, 'ws_after': ws_after, 'file_after': file_after}\n",
    );

    // 1. `vlie eval` without a daemon (dry_run + verify = no_new_errors).
    let output = run(
        config.path(),
        root.path(),
        &[
            "eval",
            "--mode",
            "dry-run",
            "--verify",
            "no_new_errors",
            "--no-sync",
            "--format",
            "json",
            script,
        ],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let cli: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(cli["ok"], true, "{cli}");
    assert_eq!(cli["tx"]["status"], "dry_run", "{cli}");
    assert_eq!(cli["tx"]["diagnostics_delta"]["fixed"], 1, "{cli}");
    assert_eq!(
        cli["tx"]["diagnostics_delta"]["introduced"],
        json!([]),
        "{cli}"
    );
    assert!(cli["result"]["before"].as_u64().unwrap() >= 1, "{cli}");
    assert_eq!(cli["result"]["check_scoped"], 0, "{cli}");
    assert_eq!(cli["result"]["check_default"], 0, "{cli}");
    assert_eq!(cli["result"]["ws_after"], 0, "{cli}");
    assert_eq!(cli["result"]["file_after"], 0, "{cli}");
    assert_eq!(
        std::fs::read_to_string(root.path().join("A.java")).unwrap(),
        original
    );

    // 2. In-process `vlie mcp` (dry_run + verify = no_new_errors).
    let mut mcp = McpClient::start(vlie(config.path()), root.path());
    let answer = mcp.eval(&json!({
        "script": script,
        "mode": "dry_run",
        "verify": "no_new_errors",
        "no_sync": true
    }));
    assert_eq!(answer["isError"], false, "{answer}");
    let structured = &answer["structuredContent"];
    assert_eq!(structured["ok"], true, "{answer}");
    assert_eq!(structured["tx"]["status"], "dry_run", "{answer}");
    assert_eq!(
        structured["tx"]["diagnostics_delta"]["fixed"], 1,
        "{answer}"
    );
    assert_eq!(
        structured["tx"]["diagnostics_delta"]["introduced"],
        json!([]),
        "{answer}"
    );
    assert!(
        structured["result"]["before"].as_u64().unwrap() >= 1,
        "{answer}"
    );
    assert_eq!(structured["result"]["check_scoped"], 0, "{answer}");
    assert_eq!(structured["result"]["check_default"], 0, "{answer}");
    assert_eq!(structured["result"]["ws_after"], 0, "{answer}");
    assert_eq!(structured["result"]["file_after"], 0, "{answer}");
    assert_eq!(
        std::fs::read_to_string(root.path().join("A.java")).unwrap(),
        original
    );

    // 3. Committing the verified fix under `no_new_errors` lands it cleanly.
    let committed = mcp.eval(&json!({
        "script": "tx.apply_code_action('add-import:p.Single')",
        "mode": "commit",
        "verify": "no_new_errors",
        "allow_dirty": true,
        "no_sync": true
    }));
    assert_eq!(committed["isError"], false, "{committed}");
    assert_eq!(
        committed["structuredContent"]["tx"]["status"], "committed",
        "{committed}"
    );
    assert_eq!(
        committed["structuredContent"]["tx"]["diagnostics_delta"]["fixed"], 1,
        "{committed}"
    );
    assert_eq!(
        committed["structuredContent"]["tx"]["diagnostics_delta"]["introduced"],
        json!([]),
        "{committed}"
    );
    assert!(
        std::fs::read_to_string(root.path().join("A.java"))
            .unwrap()
            .contains("import p.Single;")
    );
    mcp.finish();
}

/// REQ-0668, REQ-6221: through the real `vlied` host, reads after staging see
/// creates, renames, deletes, and symbol edits without touching disk, and
/// explicit `ws.diagnostics(..., overlays = [...])` layers on top of staged
/// edits instead of discarding them.
#[test]
fn mcp_staged_reads_and_layered_overlays_preserve_staged_edits() {
    let config = tempfile::tempdir().unwrap();
    let root = crate::smoke::import_fix_project("");
    write(root.path(), "B.java", "class B {}\n");
    write(root.path(), "Extra.java", "class Extra {}\n");
    write(root.path(), "OldName.java", "class OldName {}\n");
    let original_a = std::fs::read_to_string(root.path().join("A.java")).unwrap();

    let mut mcp = McpClient::start(vlie(config.path()), root.path());

    // 1. Staged reads over create, rename, delete, and symbol edit.
    let staged_script = concat!(
        "tx.apply_code_action('add-import:p.Single')\n",
        "tx.create_file('Added.java', 'class Added { int v; }\\n')\n",
        "tx.delete_file('Extra.java')\n",
        "tx.rename_file('OldName.java', 'NewName.java', update_references = False)\n",
        "tx.rename_symbol('p.Single', 'Renamed')\n",
        "{\n",
        "    'added': [d.name for d in ws.file('Added.java').declarations()],\n",
        "    'deleted_gone': ws.file('Extra.java') == None,\n",
        "    'old_gone': ws.file('OldName.java') == None,\n",
        "    'new_present': ws.file('NewName.java') != None,\n",
        "    'renamed': ws.find('p.Renamed').total,\n",
        "}\n",
    );
    let answer = mcp.eval(&json!({
        "script": staged_script,
        "mode": "dry_run",
        "no_sync": true
    }));
    assert_eq!(answer["isError"], false, "{answer}");
    assert_eq!(
        answer["structuredContent"]["result"],
        json!({
            "added": ["Added", "v"],
            "deleted_gone": true,
            "old_gone": true,
            "new_present": true,
            "renamed": 1,
        }),
        "{answer}"
    );
    assert!(!root.path().join("Added.java").exists());
    assert!(root.path().join("Extra.java").exists());
    assert!(root.path().join("OldName.java").exists());

    // 2. Explicit overlays layer on top of staged edits without losing them.
    let layered_script = concat!(
        "tx.apply_code_action('add-import:p.Single')\n",
        "diags = ws.diagnostics(['A.java', 'B.java'], overlays = [{'path': 'B.java', 'text': 'class B { boolean x = 1; }\\n'}]).items\n",
        "{'a_count': len([d for d in diags if d.file == 'A.java']), 'b_codes': [d.code for d in diags if d.file == 'B.java'], 'diags': diags}\n",
    );
    let layered = mcp.eval(&json!({
        "script": layered_script,
        "mode": "dry_run",
        "no_sync": true
    }));
    assert_eq!(layered["isError"], false, "{layered}");
    let structured = &layered["structuredContent"];
    assert_eq!(structured["result"]["a_count"], 0, "{layered}");
    assert!(
        structured["result"]["b_codes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|code| code == "J08001"),
        "{layered}"
    );
    assert!(
        structured["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|diag| diag["file"] == "B.java"
                && diag["code"] == "J08001"
                && diag["text_source"] == "overlay"),
        "{layered}"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("A.java")).unwrap(),
        original_a
    );
    mcp.finish();
}
