// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! MCP session startup, replies, and shutdown through the daemon.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::JoinHandle;

use serde_json::{Value, json};
use vlie_testsuite::{LspClient, McpClient, file_uri};

use super::parity::write_build;
use super::process::{children, descendants, interrupt, interruptible};
use super::{Home, eventually, is_running, project};

fn start(mut command: Command, root: &Path) -> (Child, JoinHandle<()>) {
    let mut child = command
        .arg("mcp")
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.as_mut().unwrap(),
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"vlie_eval","arguments":{"script":"workspace.files().total","no_sync":true},
        "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28",
        "io.modelcontextprotocol/clientCapabilities":{}}}})
    )
    .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut line = String::new();
        let mut reader = BufReader::new(stdout);
        reader.read_line(&mut line).unwrap();
        let _ = send.send(line);
        // Keep the output stream open until the session ends.
        assert!(reader.lines().next().is_none());
    });
    let line = receive
        .recv_timeout(super::PATIENCE)
        .unwrap_or_else(|error| {
            let _ = child.kill();
            panic!("MCP did not answer: {error}");
        });
    let answer: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    assert_eq!(answer["result"]["content"][0]["text"], "2\n", "{answer}");
    (child, reader)
}

/// Answer a workspace request and close the input stream cleanly.
pub(super) fn mcp(command: Command, root: &Path) {
    let (mut child, reader) = start(command, root);
    drop(child.stdin.take());
    eventually("MCP exits after EOF", || {
        child.try_wait().unwrap().is_some()
    });
    assert!(child.wait().unwrap().success());
    reader.join().unwrap();
}

/// REQ-0761: MCP starts the matching daemon even before a check runs.
#[test]
fn mcp_starts_the_daemon() {
    let home = Home::new();
    let root = project();
    mcp(home.vlie(), root.path());
    home.only_daemon();
    assert_eq!(home.answered(), 1, "{}", home.log());
}

/// REQ-0676: stopping the daemon ends an MCP session whose input is still open.
#[test]
fn daemon_management_stops_open_mcp() {
    let home = Home::new();
    let root = project();
    let (mut child, reader) = start(home.vlie(), root.path());
    let pid = home.only_daemon();
    assert!(child.try_wait().unwrap().is_none());
    assert!(
        home.vlie()
            .args(["daemon", "stop"])
            .status()
            .unwrap()
            .success()
    );
    eventually("MCP client stops with input still open", || {
        child.try_wait().unwrap().is_some()
    });
    eventually("MCP daemon stops", || !is_running(pid));
    reader.join().unwrap();
}

/// The server's own shutdown terminates each live subscription explicitly.
#[test]
fn daemon_shutdown_completes_live_mcp_subscriptions() {
    let (home, root) = (Home::new(), project());
    let mut agent = McpClient::start(home.vlie(), root.path());
    let subscription_key = "io.modelcontextprotocol/subscriptionId";
    for id in 1..=32 {
        agent.send(
            Some(id),
            "subscriptions/listen",
            json!({"notifications":{}}),
        );
        let ack = agent.receive();
        assert_eq!(
            ack["method"], "notifications/subscriptions/acknowledged",
            "{ack}"
        );
        assert_eq!(ack["params"]["_meta"][subscription_key], id, "{ack}");
    }
    agent.send(None, "notifications/cancelled", json!({"requestId":2}));
    agent.send(Some(33), "ping", json!({}));
    assert_eq!(agent.receive()["id"], 33);
    assert!(
        home.vlie()
            .args(["daemon", "stop"])
            .status()
            .unwrap()
            .success()
    );
    let mut remaining: std::collections::BTreeSet<_> = (1..=32).filter(|id| *id != 2).collect();
    for _ in 0..31 {
        let cancelled = agent.receive();
        let id = cancelled["params"]["requestId"].as_u64().unwrap();
        assert!(remaining.remove(&id), "unexpected subscription {id}");
        assert_eq!(
            cancelled["method"], "notifications/cancelled",
            "{cancelled}"
        );
        assert_eq!(cancelled["params"]["requestId"], id, "{cancelled}");
        assert_eq!(
            cancelled["params"]["_meta"][subscription_key], id,
            "{cancelled}"
        );
        let complete = agent.receive();
        assert_eq!(complete["id"], id, "{complete}");
        assert_eq!(complete["result"]["resultType"], "complete", "{complete}");
        assert_eq!(
            complete["result"]["_meta"][subscription_key], id,
            "{complete}"
        );
    }
    assert!(remaining.is_empty());
}

/// What `answer`'s script gave, as text.
fn text(answer: &Value) -> &str {
    assert_eq!(answer["isError"], false, "{answer}");
    answer["content"][0]["text"].as_str().unwrap()
}

/// How many scripts the daemon ran on a session in `state`.
fn runs_on(home: &Home, state: &str) -> usize {
    home.log()
        .matches(&format!("a script reads a {state} session"))
        .count()
}

/// REQ-6222, REQ-0760: an agent's session reads the workspace the daemon
/// already holds, whether another agent or a command loaded it, and no
/// session has a process of its own.
#[test]
fn a_later_session_answers_from_the_warm_workspace() {
    let (home, root) = (Home::new(), project());
    let files = json!({"script":"workspace.files().total"});
    for (warm, cold) in [(0, 1), (1, 1)] {
        let mut agent = McpClient::start(home.vlie(), root.path());
        assert_eq!(text(&agent.eval(&files)), "2\n");
        assert_eq!(runs_on(&home, "cold"), cold, "{}", home.log());
        assert_eq!(runs_on(&home, "warm"), warm, "{}", home.log());
        assert_eq!(children(home.only_daemon()), Vec::<u32>::new());
        agent.finish();
    }
    let checked = home
        .vlie()
        .args(["check", "--all", "--project"])
        .arg(root.path())
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&checked.stderr);
    assert!(report.contains("Warm run"), "{report}");

    let (home, root) = (Home::new(), project());
    super::assert_checked(&super::check(home.vlie(), root.path()));
    let mut agent = McpClient::start(home.vlie(), root.path());
    assert_eq!(text(&agent.eval(&files)), "2\n");
    assert_eq!(runs_on(&home, "warm"), 1, "{}", home.log());
    agent.finish();
    home.only_daemon();
}

/// REQ-0722: one query gives one answer in the server's own process and
/// through the daemon, on a session just loaded and on a warm one.
#[test]
fn a_query_answers_the_same_in_process_and_through_the_daemon() {
    let (home, root) = (Home::new(), project());
    let write = |path: &str, text: &str| {
        let path = root.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "p/Shape.java",
        "package p;\npublic class Shape {\n    public int side;\n    int bad = \"\";\n    \
         public int area(int by) { return side * by; }\n}\n",
    );
    write(
        "q/use.kt",
        "package q\nimport p.Shape\nfun measure(shape: Shape): Int {\n    val by = shape.side\n    \
         by = 2\n    return shape.area(by)\n}\n",
    );
    write(
        ".vlie/extensions/count-files/vlie-extension.toml",
        "[extension]\nid = \"count-files\"\nversion = \"1.0.0\"\napi = \">=2.0, <3.0\"\n\
         kinds = [\"script\"]\n\n[script]\nentry = \"main.star\"\nname = \"count-files\"\n\
         description = \"Counts files.\"\n\n[script.args.glob]\ntype = \"string\"\n\
         default = \"**\"\ndescription = \"Which files.\"\n",
    );
    write(
        ".vlie/extensions/count-files/main.star",
        "def main(args):\n    return workspace.files(args.glob).total\n",
    );
    trust(&home, root.path());
    let queries = [
        json!({"name":"count-files","args":{"glob":"**/*.kt"}}),
        json!({"script":"{'found': workspace.diagnostics().items}"}),
        json!({"script":"[r for r in workspace.find('p.Shape#area').items[0].refs().items]"}),
        json!({"script":"[d.target for f in workspace.files().items for d in f.declarations()]"}),
        json!({"script":"print('seen')\nworkspace.find('nothing.Here').total"}),
        json!({"script":"workspace.files().total", "disk":true}),
        json!({"script":"workspace.missing"}),
        json!({"script":"40 + 2"}),
    ];
    let mut alone = home.vlie();
    alone.arg("--no-daemon");
    let mut alone = McpClient::start(alone, root.path());
    let mut agent = McpClient::start(home.vlie(), root.path());
    let expected: Vec<Value> = queries.iter().map(|query| alone.eval(query)).collect();
    for round in ["cold", "warm"] {
        for (query, expected) in queries.iter().zip(&expected) {
            assert_eq!(&agent.eval(query), expected, "{round}: {query}");
        }
    }
    let found = &expected[1];
    let found = found["structuredContent"]["diagnostics"]
        .as_array()
        .unwrap();
    for file in ["B.java", "p/Shape.java", "q/use.kt"] {
        assert!(found.iter().any(|d| d["file"] == file), "{file}: {found:?}");
    }
    alone.finish();
    agent.finish();
    assert_eq!(runs_on(&home, "cold"), 1, "{}", home.log());
    assert!(runs_on(&home, "warm") > queries.len(), "{}", home.log());
}

/// REQ-0766: each call of an open session sees what changed on disk since
/// the one before, the settings included.
#[test]
fn a_call_sees_what_changed_on_disk() {
    let (home, root) = (Home::new(), project());
    let mut agent = McpClient::start(home.vlie(), root.path());
    let types = json!({"script":
        "[d.target for f in workspace.files().items for d in f.declarations()]"});
    assert_eq!(text(&agent.eval(&types)), "[\"A.java::A\",\"B.java::B\"]\n");
    std::fs::write(root.path().join("A.java"), "class Renamed {}\n").unwrap();
    std::fs::write(root.path().join("C.java"), "class C {}\n").unwrap();
    std::fs::remove_file(root.path().join("B.java")).unwrap();
    assert_eq!(text(&agent.eval(&types)), "[\"Renamed\",\"C.java::C\"]\n");
    assert_eq!(runs_on(&home, "warm"), 1, "{}", home.log());

    std::fs::write(
        root.path().join(".vlie.toml"),
        "[starlark]\nscript_ticks = 5\n",
    )
    .unwrap();
    let refused = agent.eval(&types);
    assert_eq!(refused["isError"], true, "{refused}");
    let reason = refused["content"][0]["text"].as_str().unwrap();
    assert!(reason.contains("more than 5 ticks"), "{refused}");
    agent.finish();
}

/// A script that runs far longer than any test, in a workspace that lets it.
fn endless(root: &Path) -> Value {
    std::fs::write(
        root.join(".vlie.toml"),
        "[starlark]\nscript_ticks = 1000000000\nscript_deadline_seconds = 600\n",
    )
    .unwrap();
    json!({"name":"vlie_eval","arguments":{"script":"def run():
    print(workspace.files().total)
    for _ in range(1000000000):
        workspace.diagnostics()
run()"}})
}

/// REQ-0788: a cancelled script ends and leaves the session warm for the
/// next call.
#[test]
fn a_cancelled_script_leaves_the_session_warm() {
    let (home, root) = (Home::new(), project());
    let script = endless(root.path());
    let mut agent = McpClient::start(home.vlie(), root.path());
    let files = json!({"script":"workspace.files().total"});
    assert_eq!(text(&agent.eval(&files)), "2\n");
    agent.send(Some(50), "tools/call", script);
    // The session is ready by then, and only the script is left to cancel.
    eventually("the script starts", || runs_on(&home, "warm") == 1);
    agent.send(None, "notifications/cancelled", json!({"requestId":50}));
    assert_eq!(text(&agent.eval(&files)), "2\n");
    assert_eq!(runs_on(&home, "cold"), 1, "{}", home.log());
    assert_eq!(runs_on(&home, "warm"), 2, "{}", home.log());
    agent.finish();
}

/// REQ-1300: a script, and the diagnostics sweep in it, answer while a check
/// of another workspace holds every batch worker, on a session that is
/// loaded for the call as on a warm one.
#[test]
fn a_script_answers_while_a_check_holds_every_batch_worker() {
    let (home, root) = (Home::new(), project());
    let busy = tempfile::tempdir().unwrap();
    std::fs::write(busy.path().join("Busy.java"), "class Busy {}\n").unwrap();
    let mut check = home.saturate(busy.path());
    let mut agent = McpClient::start(home.vlie(), root.path());
    let sweep = json!({"script":
        "len([d for d in workspace.diagnostics().items if d.file == 'B.java']) > 0"});
    for state in ["cold", "warm"] {
        assert_eq!(text(&agent.eval(&sweep)), "true\n");
        assert_eq!(runs_on(&home, state), 1, "{}", home.log());
    }
    assert!(
        check.try_wait().unwrap().is_none(),
        "the check holds its lane"
    );
    agent.finish();
    std::fs::write(busy.path().join(".vlie-probe-release"), "").unwrap();
    eventually("the check ends", || check.try_wait().unwrap().is_some());
    assert!(check.wait().unwrap().success());
}

/// REQ-8265: an interrupt or a lost client ends a session whose script runs,
/// and the workspace then answers another.
#[test]
fn a_session_that_ends_early_ends_its_script() {
    let (home, root) = (Home::new(), project());
    let script = endless(root.path());
    let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
        "name":script["name"],"arguments":script["arguments"],
        "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28",
        "io.modelcontextprotocol/clientCapabilities":{}}}});
    let runs = || runs_on(&home, "cold") + runs_on(&home, "warm");
    for lost in [false, true] {
        let before = runs();
        let mut client = interruptible(&mut home.vlie())
            .args(["mcp", "--root"])
            .arg(root.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        writeln!(client.stdin.as_mut().unwrap(), "{request}").unwrap();
        eventually("the script starts", || runs() > before);
        if lost {
            client.kill().unwrap();
        } else {
            interrupt(client.id());
        }
        eventually("the client ends", || client.try_wait().unwrap().is_some());
        // Calls on one root take turns, so this waits for the script's end.
        let mut agent = McpClient::start(home.vlie(), root.path());
        let answer = agent.eval(&json!({"script":"workspace.files().total"}));
        assert_eq!(text(&answer), "2\n");
        agent.finish();
    }
    home.only_daemon();
}

/// Trusts `root` in the configuration of `home`.
fn trust(home: &Home, root: &Path) {
    let trusted = home
        .vlie()
        .args(["--no-daemon", "trust", "--grant"])
        .arg(root)
        .output()
        .unwrap();
    assert!(trusted.status.success(), "{trusted:?}");
}

/// REQ-0678: a call brings the project model up to date first.
#[test]
fn a_call_syncs_a_changed_build_first() {
    let (home, root) = (Home::new(), project());
    write_build(
        root.path(),
        "mkdir -p .vlie && cp model.json .vlie/sync-output.json",
        "if not exist .vlie mkdir .vlie\ncopy model.json .vlie\\sync-output.json >nul",
    );
    std::fs::create_dir(root.path().join("src")).unwrap();
    std::fs::write(root.path().join("src/Built.java"), "class Built {}\n").unwrap();
    trust(&home, root.path());
    let mut agent = McpClient::start(home.vlie(), root.path());
    let types = json!({"script":
        "[d.target for f in workspace.files().items for d in f.declarations()]"});
    // A one-letter name also names a library's class, so its file goes first.
    assert_eq!(
        text(&agent.eval(&types)),
        "[\"A.java::A\",\"B.java::B\",\"Built\"]\n"
    );
    assert!(root.path().join(".vlie/project.json").is_file());
    assert_eq!(children(home.only_daemon()), Vec::<u32>::new());
    agent.finish();
}

/// REQ-0788: cancelling a call ends the build tool it waits for and whatever
/// that started.
#[test]
fn a_cancelled_call_ends_its_build() {
    let (home, root) = (Home::new(), project());
    write_build(
        root.path(),
        "touch started\nsleep 600",
        "echo started > started\nping -n 600 127.0.0.1 >nul",
    );
    trust(&home, root.path());
    let mut agent = McpClient::start(home.vlie(), root.path());
    let call = json!({"name":"vlie_eval","arguments":{"script":"workspace.files().total"}});
    agent.send(Some(50), "tools/call", call);
    eventually("the build tool runs", || {
        root.path().join("started").exists() && descendants(home.only_daemon()).len() >= 3
    });
    let running = descendants(home.only_daemon());
    agent.send(None, "notifications/cancelled", json!({"requestId":50}));
    eventually("the build tool ends", || {
        !running.iter().any(|&process| is_running(process))
    });
    let files = json!({"script":"workspace.files().total", "no_sync":true});
    assert_eq!(text(&agent.eval(&files)), "2\n");
    agent.finish();
}

/// What `vlie mcp` answers for `script` in a dry run that checks `verify`.
fn dry_run(command: Command, root: &Path, script: &str, verify: &str) -> Value {
    let mut agent = McpClient::start(command, root);
    let answer = agent.eval(&json!({
        "script": script,
        "mode": "dry_run",
        "verify": verify,
        "no_sync": true,
    }));
    agent.finish();
    assert_eq!(answer["isError"], false, "{answer}");
    answer["structuredContent"].clone()
}

/// REQ-0668, REQ-6221: through `vlied`, a script that stages an import fix
/// sees its diagnostic gone from `tx.check`, while the file on disk and the
/// attached editor's published diagnostics stay as they were. The same script
/// gives the same bytes without an editor and without a daemon.
#[test]
fn a_staged_read_takes_the_write_turn_and_leaks_nothing() {
    let home = Home::new();
    let project = crate::smoke::import_fix_project("");
    let root = project.path().canonicalize().unwrap();
    let file = root.join("A.java");
    let saved = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        root.join("p/Other.java"),
        "package p;\npublic class Other {}\n",
    )
    .unwrap();
    let kotlin = "class Uses {\n    val other: Other? = null\n}\n";
    std::fs::write(root.join("Uses.kt"), kotlin).unwrap();
    let script = concat!(
        "def errors(page):\n",
        "    return sorted([d.file + ':' + d.code for d in page.items if d.severity == 'error'])\n",
        "before = errors(ws.diagnostics())\n",
        "tx.apply_code_action('add-import:p.Single')\n",
        "tx.insert('Uses.kt', 0, 'import p.Other\\n')\n",
        "{'before': before, 'checked': errors(tx.check()), ",
        "'named': errors(tx.check(['A.java'])), ",
        "'types': [d.name for d in ws.file('A.java').declarations()]}\n",
    );

    let mut editor = LspClient::start(home.vlie());
    editor.initialize(&root, &json!(std::process::id()));
    let uri = file_uri(&file);
    editor.send(
        &json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
        "textDocument": {"uri": uri, "languageId": "java", "version": 1, "text": saved}}}),
    );
    let published = |message: &Value| {
        message["method"] == "textDocument/publishDiagnostics" && message["params"]["uri"] == uri
    };
    let unresolved = |message: &Value| {
        message["params"]["diagnostics"]
            .as_array()
            .is_some_and(|diagnostics| !diagnostics.is_empty())
    };
    // The two arrive in either order.
    let (mut reported, mut collected) = (false, false);
    editor.receive_until(|message| {
        reported |= published(message) && unresolved(message);
        collected |= message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished";
        reported && collected
    });

    let through_editor = dry_run(home.vlie(), &root, script, "no_new_errors");
    assert!(
        home.log().contains("a script reads the editor's workspace"),
        "{}",
        home.log()
    );
    assert_eq!(through_editor["result"]["checked"], json!([]));
    assert_eq!(through_editor["result"]["named"], json!([]));
    assert_eq!(through_editor["result"]["types"], json!(["A", "s"]));
    let before = through_editor["result"]["before"].as_array().unwrap();
    assert_eq!(before.len(), 2, "{through_editor}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);

    // Whatever the server published up to this answer still has the error.
    editor.send(
        &json!({"jsonrpc": "2.0", "id": 900, "method": "textDocument/documentSymbol",
        "params": {"textDocument": {"uri": uri}}}),
    );
    editor.receive_until(|message| {
        if published(message) {
            assert!(unresolved(message), "{message}");
        }
        message["id"] == 900 && message.get("method").is_none()
    });
    drop(editor);

    let alone = Home::new();
    let through_session = dry_run(alone.vlie(), &root, script, "no_new_errors");
    assert_eq!(runs_on(&alone, "cold"), 1, "{}", alone.log());
    let mut in_process = crate::script_cli::vlie(alone.runtime().path());
    in_process.env("VLIE_NO_DAEMON", "1");
    let without_daemon = dry_run(in_process, &root, script, "no_new_errors");
    assert_eq!(through_editor, without_daemon);
    assert_eq!(through_session, without_daemon);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);
}

/// REQ-0668: a result that shows a staged declaration, or staged diagnostics
/// with their fixes, is read from the staged state through `vlied` as it is
/// without a daemon.
#[test]
fn a_returned_staged_value_is_the_same_with_and_without_a_daemon() {
    let home = Home::new();
    let project = crate::smoke::import_fix_project("");
    let root = project.path().canonicalize().unwrap();
    let script = concat!(
        "tx.create_file('New.java', 'class New { Single s; }')\n",
        "{'declaration': ws.find('New').items[0], ",
        "'workspace': ws.diagnostics(['New.java']).items, ",
        "'file': ws.file('New.java').diagnostics()}\n",
    );
    let through_daemon = dry_run(home.vlie(), &root, script, "parse_ok");
    assert_eq!(runs_on(&home, "cold"), 1, "{}", home.log());
    let mut in_process = crate::script_cli::vlie(home.runtime().path());
    in_process.env("VLIE_NO_DAEMON", "1");
    let alone = dry_run(in_process, &root, script, "parse_ok");
    assert_eq!(through_daemon, alone);
    let result = &alone["result"];
    assert_eq!(result["declaration"]["name"], "New", "{alone}");
    assert_eq!(
        result["declaration"]["location"]["path"], "New.java",
        "{alone}"
    );
    for list in ["workspace", "file"] {
        assert_eq!(result[list][0]["file"], "New.java", "{alone}");
    }
    assert_ne!(alone["diagnostics"][0]["codeActions"], json!([]), "{alone}");
}
