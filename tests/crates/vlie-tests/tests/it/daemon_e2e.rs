// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An editor, an agent and the command line on one workspace and one daemon,
//! through the harness of `vlie-testsuite` (`SPC-0755`).

use serde_json::{Value, json};
use vlie_testsuite::{EndToEnd, LspClient, McpClient, file_uri};

const JAVA: &str = "class A {
    void f() {
        final int x = 1;
        x = 2;
    }
}
";
const KOTLIN: &str = "fun f() {
    val a = 1
    a = 2
}
";
const CLEAN: &str = "class A {
    void f() {
        int x = 1;
        x = 2;
    }
}
";

/// A diagnostic as every surface states it: the file, the one-based line and
/// column, the code and the message.
type Found = (String, u64, u64, String, String);

fn workspace(files: &[(&str, &str)]) -> EndToEnd {
    EndToEnd::new(crate::vlie_bin(), files)
}

/// The source files' diagnostics among JSON objects of `vlie check`. A
/// workspace without a build also has warnings of its own, which belong to no
/// document an editor pulls.
fn reported(objects: &[Value]) -> Vec<Found> {
    let mut found: Vec<Found> = objects
        .iter()
        // A record of where a file's text came from is no diagnostic.
        .filter(|object| object.get("code").is_some() && is_source(object))
        .map(|object| {
            let text = |key: &str| object[key].as_str().unwrap().to_owned();
            // Ranges count from zero, as the protocol's do.
            let start = &object["range"]["start"];
            (
                text("file"),
                start["line"].as_u64().unwrap() + 1,
                start["character"].as_u64().unwrap() + 1,
                text("code"),
                text("message"),
            )
        })
        .collect();
    found.sort();
    found
}

fn is_source(object: &Value) -> bool {
    object["file"]
        .as_str()
        .is_some_and(|file| file.starts_with("src/"))
}

fn checked(workspace: &EndToEnd, args: &[&str]) -> Vec<Value> {
    let output = workspace.run_on_root(args);
    assert!(matches!(output.status.code(), Some(0 | 1)), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The result of an agent that asks for every diagnostic, with `disk` given
/// or left out.
fn asked(agent: &mut McpClient, disk: Option<bool>) -> Value {
    let mut arguments = json!({"script": "{'found': workspace.diagnostics().items}"});
    if let Some(disk) = disk {
        arguments["disk"] = json!(disk);
    }
    let result = agent.eval(&arguments);
    assert_eq!(result["isError"], false, "{result}");
    result
}

fn objects(result: &Value) -> &[Value] {
    result["structuredContent"]["diagnostics"]
        .as_array()
        .map_or(&[], Vec::as_slice)
}

/// Waits until the editor's server has indexed the workspace and collected
/// its usages, and returns how often it said each.
fn indexed(editor: &mut LspClient) -> (usize, usize) {
    let (mut indexed, mut collected) = (0, 0);
    editor.receive_until(|message| {
        count(message, &mut indexed, &mut collected);
        collected > 0
    });
    (indexed, collected)
}

fn count(message: &Value, indexed: &mut usize, collected: &mut usize) {
    if message["method"] != "$/logTrace" {
        return;
    }
    let text = message["params"]["message"].as_str().unwrap_or_default();
    *indexed += usize::from(text.starts_with("indexed "));
    *collected += usize::from(text == "usage collection finished");
}

fn open(editor: &mut LspClient, workspace: &EndToEnd, path: &str, text: &str) {
    let language = if path.ends_with(".kt") {
        "kotlin"
    } else {
        "java"
    };
    editor.send(
        &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
            "textDocument":{"uri":file_uri(&workspace.root().join(path)),
                "languageId":language,"version":1,"text":text}
        }}),
    );
}

/// Replaces the editor's buffer of `path`, without saving it.
fn edit(editor: &mut LspClient, workspace: &EndToEnd, path: &str, text: &str) {
    editor.send(
        &json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{
            "textDocument":{"uri":file_uri(&workspace.root().join(path)),"version":2},
            "contentChanges":[{"text":text}]
        }}),
    );
}

/// The editor's diagnostics of `path`, pulled. The answer also says that the
/// server took every change sent before.
fn pulled(editor: &mut LspClient, workspace: &EndToEnd, id: u64, path: &str) -> Vec<Found> {
    editor.send(
        &json!({"jsonrpc":"2.0","id":id,"method":"textDocument/diagnostic","params":{
            "textDocument":{"uri":file_uri(&workspace.root().join(path))}
        }}),
    );
    let reply = editor.receive_until(|message| message["id"] == id && message["method"].is_null());
    let mut found: Vec<Found> = reply["result"]["items"]
        .as_array()
        .unwrap_or_else(|| panic!("{reply}"))
        .iter()
        .map(|item| {
            let start = &item["range"]["start"];
            (
                path.to_owned(),
                start["line"].as_u64().unwrap() + 1,
                start["character"].as_u64().unwrap() + 1,
                item["code"].as_str().unwrap().to_owned(),
                item["message"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    found.sort();
    found
}

fn stop(mut editor: LspClient) {
    editor.send(&json!({"jsonrpc":"2.0","id":99,"method":"shutdown"}));
    editor.receive_until(|message| message["id"] == 99);
    editor.send(&json!({"jsonrpc":"2.0","method":"exit"}));
    assert_eq!(editor.exit_code(), 0);
}

/// REQ-1009, REQ-0722: the editor, the command line and an agent report the
/// same diagnostics for one state of a workspace.
#[test]
fn every_surface_reports_the_same_diagnostics() {
    let workspace = workspace(&[("src/A.java", JAVA), ("src/B.kt", KOTLIN)]);
    let mut editor = workspace.editor();
    open(&mut editor, &workspace, "src/A.java", JAVA);
    open(&mut editor, &workspace, "src/B.kt", KOTLIN);
    indexed(&mut editor);

    let command_line = reported(&checked(
        &workspace,
        &["check", "--all", "--format", "json", "--project"],
    ));
    let files: Vec<&str> = command_line.iter().map(|found| found.0.as_str()).collect();
    assert_eq!(files, ["src/A.java", "src/B.kt"], "{command_line:?}");

    let mut from_editor = pulled(&mut editor, &workspace, 2, "src/A.java");
    from_editor.extend(pulled(&mut editor, &workspace, 3, "src/B.kt"));
    assert_eq!(from_editor, command_line);

    let mut agent = workspace.agent();
    assert_eq!(reported(objects(&asked(&mut agent, None))), command_line);
    agent.finish();
    stop(editor);
}

/// The records of where the text of each unsaved file came from, in file
/// order: the last block of a result.
fn text_sources(result: &Value) -> Vec<(String, String)> {
    let blocks = result["content"].as_array().unwrap();
    let last = blocks.last().unwrap()["text"].as_str().unwrap();
    last.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|record| {
            Some((
                record["file"].as_str()?.to_owned(),
                record["text_source"].as_str()?.to_owned(),
            ))
        })
        .collect()
}

fn from(source: &str, files: &[&str]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|&file| (file.to_owned(), source.to_owned()))
        .collect()
}

/// REQ-0767: an agent reads what the editor holds unsaved, a file never
/// saved included, unless it asks for the disk, and is told which it read.
#[test]
fn an_agent_sees_the_editors_unsaved_text() {
    const CLEAN_KOTLIN: &str = "fun f() {\n    var a = 1\n    a = 2\n}\n";
    let workspace = workspace(&[("src/A.java", CLEAN), ("src/B.kt", CLEAN_KOTLIN)]);
    let mut editor = workspace.editor();
    open(&mut editor, &workspace, "src/A.java", CLEAN);
    open(&mut editor, &workspace, "src/B.kt", CLEAN_KOTLIN);
    indexed(&mut editor);
    let mut agent = workspace.agent();
    let nothing_unsaved = asked(&mut agent, None);
    assert_eq!(reported(objects(&nothing_unsaved)), []);
    assert_eq!(text_sources(&nothing_unsaved), []);

    let added = JAVA.replace("class A", "class C");
    edit(&mut editor, &workspace, "src/A.java", JAVA);
    edit(&mut editor, &workspace, "src/B.kt", KOTLIN);
    open(&mut editor, &workspace, "src/C.java", &added);
    let buffer = pulled(&mut editor, &workspace, 2, "src/A.java");
    assert_eq!(buffer.len(), 1, "{buffer:?}");

    let files = ["src/A.java", "src/B.kt", "src/C.java"];
    let unsaved = asked(&mut agent, None);
    // No worker loaded the workspace apart from the editor's.
    assert_eq!(workspace.logged("a script reads the editor's workspace"), 2);
    let found = reported(objects(&unsaved));
    let found_in: Vec<&str> = found.iter().map(|found| found.0.as_str()).collect();
    assert_eq!(found_in, files, "{unsaved}");
    assert_eq!(found[0], buffer[0]);
    for object in objects(&unsaved).iter().filter(|object| is_source(object)) {
        assert_eq!(object["text_source"], "overlay", "{unsaved}");
    }
    assert_eq!(text_sources(&unsaved), from("overlay", &files));

    // Files without a diagnostic are named too.
    let saved = asked(&mut agent, Some(true));
    assert_eq!(reported(objects(&saved)), [], "{saved}");
    assert_eq!(text_sources(&saved), from("disk", &files));
    agent.finish();

    // An agent that opted out of the daemon doesn't ask it (REQ-0762).
    let mut flag = workspace.vlie();
    flag.arg("--no-daemon");
    let mut variable = workspace.vlie();
    variable.env("VLIE_NO_DAEMON", "1");
    let mut disabled = workspace.vlie();
    disabled.env("VLIE_DAEMON_ENABLED", "false");
    for command in [flag, variable, disabled] {
        let mut agent = McpClient::start(command, workspace.root());
        let result = asked(&mut agent, None);
        assert_eq!(reported(objects(&result)), [], "{result}");
        assert_eq!(text_sources(&result), [], "{result}");
        agent.finish();
    }
    stop(editor);
}

/// REQ-6222: an agent reads the workspace an attached editor already has.
/// REQ-0665: an edit while its script runs starts the script again on the
/// text the edit left.
#[test]
fn an_agent_shares_the_editors_workspace_and_follows_its_edits() {
    let workspace = workspace(&[
        ("src/A.java", CLEAN),
        (
            ".vlie.toml",
            "[starlark]\nscript_ticks = 1000000000\nscript_deadline_seconds = 600\n",
        ),
    ]);
    let mut editor = workspace.editor();
    open(&mut editor, &workspace, "src/A.java", CLEAN);
    indexed(&mut editor);
    let mut agent = workspace.agent();
    asked(&mut agent, None);
    let runs = || workspace.logged("a script reads the editor's workspace");
    assert_eq!(runs(), 1);
    // No command session was loaded beside it.
    assert_eq!(workspace.logged("a script reads a "), 0);

    let waits = "def run():
    for _ in range(1000000000):
        if workspace.find('Renamed').total:
            return [d.target for d in workspace.file('src/A.java').declarations()][:1]
run()";
    agent.send(
        Some(50),
        "tools/call",
        json!({"name":"vlie_eval","arguments":{"script":waits}}),
    );
    // The script holds its snapshot from then on.
    crate::daemon::eventually("the script starts", || runs() == 2);
    let renamed = CLEAN.replace("class A", "class Renamed");
    edit(&mut editor, &workspace, "src/A.java", &renamed);
    let reply = agent.receive();
    assert_eq!(reply["id"], 50, "{reply}");
    assert_eq!(
        reply["result"]["content"][0]["text"], "[\"Renamed\"]\n",
        "one state holds the whole edit: {reply}"
    );
    assert_eq!(
        workspace.logged("a script reads a copy of the editor's workspace"),
        1
    );
    agent.finish();
    stop(editor);
}

/// REQ-6221, REQ-0644: a transform an agent runs on an attached editor's
/// workspace passes the semantic gate in the editor's write turn, previews
/// the editor's text and commits once that text is saved.
#[test]
fn an_agents_transform_takes_the_editors_write_turn() {
    let workspace = workspace(&[
        ("src/A.java", CLEAN),
        (
            ".vlie/extensions/rename-a/vlie-extension.toml",
            r#"[extension]
id = "rename-a"
version = "0.1.0"
api = ">=2.0, <3.0"
script_api = ">=0.1.0, <0.2.0"
kinds = ["transform"]
description = "Rename A."

[transform]
entry = "rename.star"
name = "rename-a"
description = "Rename a method."
applies_to = ["**"]
"#,
        ),
        (
            ".vlie/extensions/rename-a/rename.star",
            "def main(ctx, args):\n    ctx.edits.rename(ctx.find('f').items[0], 'renamed')\n    \
             return ctx.edits\n",
        ),
    ]);
    let trusted = workspace
        .vlie()
        .current_dir(workspace.root())
        .args(["trust", "--grant"])
        .output()
        .unwrap();
    assert!(trusted.status.success(), "{trusted:?}");
    let mut editor = workspace.editor();
    open(&mut editor, &workspace, "src/A.java", CLEAN);
    indexed(&mut editor);
    let mut agent = workspace.agent();
    let rename = |mode: &str| json!({"name":"rename-a", "mode":mode, "allow_dirty":true});

    let preview = agent.eval(&rename("dry_run"));
    let tx = &preview["structuredContent"]["tx"];
    assert_eq!(tx["status"], "dry_run", "{preview}");
    assert!(
        tx["diff"].as_str().unwrap().contains("void renamed()"),
        "{preview}"
    );
    let committed = agent.eval(&rename("commit"));
    let tx = &committed["structuredContent"]["tx"];
    assert_eq!(tx["status"], "committed", "{committed}");
    assert_eq!(workspace.logged("a script reads the editor's workspace"), 2);
    let written = std::fs::read_to_string(workspace.root().join("src/A.java")).unwrap();
    assert_eq!(written, CLEAN.replace("void f()", "void renamed()"));
    agent.finish();
    stop(editor);
}

/// REQ-0767: an agent on one folder of an editor with several sees that
/// folder's files alone, with its unsaved text.
#[test]
fn an_agent_on_one_of_several_folders_sees_that_folder() {
    let workspace = workspace(&[("one/A.java", CLEAN), ("two/B.java", CLEAN)]);
    let folder = |name: &str| {
        let path = workspace.root().join(name);
        json!({"uri":file_uri(&path),"name":name})
    };
    let mut editor = LspClient::start(workspace.vlie());
    editor.send(
        &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "processId":null,"capabilities":{},"trace":"messages",
        "workspaceFolders":[folder("one"), folder("two")]}}),
    );
    editor.receive_until(|message| message["id"] == 1);
    editor.send(&json!({"jsonrpc":"2.0","method":"initialized","params":{}}));
    let unsaved = CLEAN.replace("class A", "class Unsaved");
    open(&mut editor, &workspace, "one/A.java", &unsaved);
    indexed(&mut editor);
    pulled(&mut editor, &workspace, 2, "one/A.java");

    let mut agent = McpClient::start(workspace.vlie(), &workspace.root().join("one"));
    let types = "[d.target for f in workspace.files().items for d in f.declarations()]";
    for _ in 0..2 {
        let result = agent.eval(&json!({"script":types}));
        let text = result["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("[\"Unsaved\""), "{result}");
        assert!(!text.contains("\"A\""), "{result}");
        assert_eq!(text_sources(&result), from("overlay", &["A.java"]));
    }
    agent.finish();
    stop(editor);
}

/// REQ-0762: an agent that opted out starts no daemon and reads the disk.
#[test]
fn an_opted_out_agent_starts_no_daemon() {
    let workspace = workspace(&[("src/A.java", JAVA)]);
    let mut command = workspace.vlie();
    command.arg("--no-daemon");
    let mut agent = McpClient::start(command, workspace.root());
    let result = asked(&mut agent, None);
    assert_eq!(reported(objects(&result)).len(), 1, "{result}");
    assert_eq!(text_sources(&result), [], "{result}");
    agent.finish();
    let status = workspace
        .vlie()
        .args(["daemon", "status", "--format", "json"])
        .output()
        .unwrap();
    let status: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["running"], false, "{status}");
}

/// Takes the editor's messages up to the answer to a `vlie/metrics` request,
/// counting what the server said it did.
fn heard(editor: &mut LspClient, id: u64, indexed: &mut usize, collected: &mut usize) {
    editor.send(&json!({"jsonrpc":"2.0","id":id,"method":"vlie/metrics"}));
    editor.receive_until(|message| {
        count(message, indexed, collected);
        message["id"] == id
    });
}

/// REQ-0773: with two editors and an agent attached and a check beside them
/// while the usage collection is in flight, the daemon holds one workspace,
/// indexed and collected once.
#[test]
fn attached_surfaces_share_one_workspace_and_one_usage_collection() {
    let workspace = workspace(&[("src/A.java", JAVA), ("src/B.kt", KOTLIN)]);
    // The collection stays in flight until this is dropped.
    let permit = workspace.hold_usage_collection();
    let mut editor = workspace.editor();
    let (mut times_indexed, mut collections) = (0, 0);
    editor.receive_until(|message| {
        count(message, &mut times_indexed, &mut collections);
        times_indexed > 0
    });
    let mut second = workspace.editor();
    let mut agent = workspace.agent();
    assert_eq!(reported(objects(&asked(&mut agent, None))).len(), 2);
    // The check waits for the collection, so it must run beside this test.
    let calls_before = workspace.calls_run();
    let mut check = workspace.start_on_root(&["check", "--all", "--project"]);
    crate::daemon::eventually("the daemon runs the check", || {
        workspace.calls_run() > calls_before
    });
    heard(&mut editor, 10, &mut times_indexed, &mut collections);
    heard(&mut second, 11, &mut times_indexed, &mut collections);
    let sessions = workspace.sessions();
    let sessions = sessions.as_array().unwrap();
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    assert_eq!(sessions[0]["kind"], "lsp", "{sessions:?}");
    assert_eq!(collections, 0, "the collection is still in flight");
    assert!(!check.has_exited(), "the check waits for the collection");

    drop(permit);
    let check = check.output();
    assert_eq!(check.status.code(), Some(1), "{check:?}");
    assert!(
        String::from_utf8_lossy(&check.stderr).contains("Warm run"),
        "the check used the editor's analysis: {check:?}"
    );
    if collections == 0 {
        editor.receive_until(|message| {
            count(message, &mut times_indexed, &mut collections);
            collections > 0
        });
    }
    assert_eq!(reported(objects(&asked(&mut agent, None))).len(), 2);
    agent.finish();
    for editor in [&mut second, &mut editor] {
        editor.send(&json!({"jsonrpc":"2.0","id":99,"method":"shutdown"}));
        editor.receive_until(|message| {
            count(message, &mut times_indexed, &mut collections);
            message["id"] == 99
        });
        editor.send(&json!({"jsonrpc":"2.0","method":"exit"}));
        assert_eq!(editor.exit_code(), 0);
    }
    assert_eq!((times_indexed, collections), (1, 1));
}
