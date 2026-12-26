// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Daemon-hosted commits against scripted editor connections.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};
use vlie_testsuite::{EndToEnd, LspClient, file_uri};

use super::{EDITED, SAVED, assert_refused, open, workspace};

mod snapshots;

const MIXED: &str = "tx.replace('src/A.java', 6, 7, 'X')\ntx.replace('src/B.kt', 6, 7, 'Y')";
const KOTLIN: &str = "class B\n";
const DISK_CHANGE: &str = "class B { val changed = 1 }\n";

fn project() -> EndToEnd {
    EndToEnd::new(
        crate::vlie_bin(),
        &[("src/A.java", SAVED), ("src/B.kt", KOTLIN)],
    )
}

fn trust(world: &EndToEnd) {
    assert!(world.run_on_root(&["trust", "--grant"]).status.success());
}

fn editor(world: &EndToEnd, capabilities: &Value) -> LspClient {
    let mut editor = LspClient::start(world.vlie());
    editor.initialize_with_capabilities(world.root(), &Value::Null, capabilities);
    editor
}

fn capable(world: &EndToEnd) -> LspClient {
    editor(
        world,
        &json!({"workspace": {"applyEdit": true, "workspaceEdit": {
            "documentChanges": true, "failureHandling": "abort",
            "resourceOperations": ["create", "delete", "rename"]
        }}}),
    )
}

fn request(editor: &LspClient) -> Value {
    editor.receive_until(|message| message["method"] == "workspace/applyEdit")
}

fn documents(request: &Value) -> &[Value] {
    request["params"]["edit"]["documentChanges"]
        .as_array()
        .unwrap()
}

fn assert_document(request: &Value, path: &Path, version: i32, text: &str) {
    let edits = documents(request);
    assert_eq!(edits.len(), 1, "{request}");
    assert_eq!(edits[0]["textDocument"]["uri"], file_uri(path));
    assert_eq!(edits[0]["textDocument"]["version"], version);
    assert_eq!(edits[0]["edits"][0]["newText"], text);
}

fn change(editor: &mut LspClient, path: &Path, version: i32, text: &str) {
    editor.send(
        &json!({"jsonrpc": "2.0", "method": "textDocument/didChange", "params": {
            "textDocument": {"uri": file_uri(path), "version": version},
            "contentChanges": [{"text": text}]
        }}),
    );
}

fn reply(editor: &mut LspClient, request: &Value, result: &Value) {
    editor.send(&json!({"jsonrpc": "2.0", "id": request["id"], "result": result}));
}

/// Check that a later ordinary LSP request is reached without an edit request.
fn no_edit(editor: &mut LspClient, path: &Path) {
    editor.send(
        &json!({"jsonrpc": "2.0", "id": "barrier", "method": "textDocument/documentSymbol",
        "params": {"textDocument": {"uri": file_uri(path)}}}),
    );
    editor.receive_until(|message| {
        assert_ne!(message["method"], "workspace/applyEdit", "{message}");
        message["id"] == "barrier"
    });
}

fn cli_args(script: &str) -> Vec<&str> {
    vec![
        "--format",
        "json",
        "eval",
        "--mode",
        "commit",
        "--allow-dirty",
        "--no-sync",
        script,
        "--root",
    ]
}

fn output_json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"))
}

fn status(answer: &Value, expected: &str) {
    assert_eq!(answer["tx"]["status"], expected, "{answer}");
}

#[derive(Clone, Copy)]
enum CommitReply {
    Accept,
    Reject,
    DiskConflict,
    UserChange,
    InverseRejected,
    Silence,
}

impl CommitReply {
    fn accepts(self) -> bool {
        matches!(
            self,
            Self::Accept | Self::DiskConflict | Self::UserChange | Self::InverseRejected
        )
    }

    fn disk_conflict(self) -> bool {
        matches!(
            self,
            Self::DiskConflict | Self::UserChange | Self::InverseRejected
        )
    }

    fn status(self) -> &'static str {
        match self {
            Self::Accept => "committed",
            Self::Reject | Self::Silence => "conflict",
            Self::DiskConflict => "rolled_back",
            Self::UserChange | Self::InverseRejected => "restore_incomplete",
        }
    }
}

#[derive(Clone, Copy)]
enum Surface {
    Cli,
    Mcp,
    ExplicitConfig,
}

#[derive(Clone, Copy)]
struct Scenario {
    response: CommitReply,
    surface: Surface,
    text: &'static str,
}

fn editor_commit(scenario: Scenario) {
    let world = project();
    trust(&world);
    let config = world.root().join(".vlie.toml");
    fs::write(&config, "").unwrap();
    let mut editor = capable(&world);
    let java = world.root().join("src/A.java");
    let kotlin = world.root().join("src/B.kt");
    let original = scenario.text;
    open(&mut editor, &java, original);
    std::thread::scope(|scope| {
        let evaluation = scope.spawn(|| match scenario.surface {
            Surface::Mcp => {
                let mut agent = world.agent();
                let answer = agent.eval(&json!({"script": MIXED, "mode": "commit",
                    "allow_dirty": true, "no_sync": true}));
                agent.finish();
                answer["structuredContent"].clone()
            }
            Surface::Cli | Surface::ExplicitConfig => {
                let mut args = cli_args(MIXED);
                if matches!(scenario.surface, Surface::ExplicitConfig) {
                    args.splice(..0, ["--config", config.to_str().unwrap()]);
                }
                let output = world.run_on_root(&args);
                if original != SAVED {
                    let stderr = String::from_utf8_lossy(&output.stderr);
                    assert!(stderr.contains("A.java: text_source=overlay"), "{stderr}");
                }
                output_json(&output)
            }
        });
        let forward = request(&editor);
        let changed = original.replacen("class A", "class X", 1);
        assert_document(&forward, &java, 1, &changed);
        assert_eq!(fs::read_to_string(&java).unwrap(), SAVED);
        assert_eq!(fs::read_to_string(&kotlin).unwrap(), KOTLIN);
        let response = scenario.response;
        if response.accepts() {
            change(&mut editor, &java, 2, &changed);
        }
        if response.disk_conflict() {
            fs::write(&kotlin, DISK_CHANGE).unwrap();
        }
        if matches!(response, CommitReply::UserChange) {
            change(&mut editor, &java, 3, "class X { int mine; }\n");
            // Publish the later version before the accepted reply starts rollback.
            no_edit(&mut editor, &java);
        }
        if !matches!(response, CommitReply::Silence) {
            reply(
                &mut editor,
                &forward,
                &json!({"applied": response.accepts()}),
            );
        }
        if matches!(
            response,
            CommitReply::DiskConflict | CommitReply::InverseRejected
        ) {
            let inverse = request(&editor);
            assert_document(&inverse, &java, 2, original);
            if matches!(response, CommitReply::DiskConflict) {
                change(&mut editor, &java, 3, original);
                reply(&mut editor, &inverse, &json!({"applied": true}));
            } else {
                reply(&mut editor, &inverse, &json!({"applied": false}));
            }
        }
        let answer = evaluation.join().unwrap();
        status(&answer, response.status());
        if matches!(response, CommitReply::Reject) {
            assert!(
                answer["tx"]["error"]
                    .as_str()
                    .unwrap()
                    .contains("some edits may remain")
            );
        }
        if matches!(response, CommitReply::Silence) {
            assert!(
                answer["tx"]["error"]
                    .as_str()
                    .unwrap()
                    .contains("may still land")
            );
        }
        let disk = if matches!(response, CommitReply::Accept) {
            "class Y\n"
        } else if response.disk_conflict() {
            DISK_CHANGE
        } else {
            KOTLIN
        };
        assert_eq!(fs::read_to_string(&kotlin).unwrap(), disk);
        assert_eq!(fs::read_to_string(&java).unwrap(), SAVED);
        no_edit(&mut editor, &java);
        if original != SAVED || response.accepts() {
            assert_refused(&world, &java);
        }
    });
}

fn cli_case(response: CommitReply) {
    editor_commit(Scenario {
        response,
        surface: Surface::Cli,
        text: EDITED,
    });
}

#[test]
fn editor_transaction_applies_buffer_and_disk_edits() {
    cli_case(CommitReply::Accept);
}
#[test]
fn editor_transaction_rejection_writes_nothing() {
    cli_case(CommitReply::Reject);
}
#[test]
fn editor_transaction_reverses_buffer_edit_on_disk_conflict() {
    cli_case(CommitReply::DiskConflict);
}
#[test]
fn editor_transaction_times_out_without_writing() {
    cli_case(CommitReply::Silence);
}
#[test]
fn editor_transaction_preserves_a_later_user_edit() {
    cli_case(CommitReply::UserChange);
}
#[test]
fn editor_transaction_reports_rejected_inverse() {
    cli_case(CommitReply::InverseRejected);
}
#[test]
fn editor_transaction_mcp_edits_a_clean_buffer() {
    editor_commit(Scenario {
        response: CommitReply::Accept,
        surface: Surface::Mcp,
        text: SAVED,
    });
}
#[test]
fn editor_transaction_explicit_config_fallback_reports_overlay() {
    editor_commit(Scenario {
        response: CommitReply::Accept,
        surface: Surface::ExplicitConfig,
        text: EDITED,
    });
}

#[test]
fn editor_transaction_legacy_clients_refuse_only_unsaved_text() {
    for caps in [
        json!({"workspace": {"workspaceEdit": {"documentChanges": true}}}),
        json!({"workspace": {"applyEdit": true}}),
    ] {
        for original in [SAVED, EDITED] {
            let world = project();
            trust(&world);
            let mut editor = editor(&world, &caps);
            let java = world.root().join("src/A.java");
            open(&mut editor, &java, original);
            let answer = output_json(&world.run_on_root(&cli_args(MIXED)));
            if original == SAVED {
                status(&answer, "committed");
                assert_eq!(fs::read_to_string(&java).unwrap(), "class X {}\n");
                assert_eq!(
                    fs::read_to_string(world.root().join("src/B.kt")).unwrap(),
                    "class Y\n"
                );
            } else {
                status(&answer, "refused");
                assert!(
                    answer["tx"]["error"]
                        .as_str()
                        .unwrap()
                        .contains("versioned workspace/applyEdit")
                );
                assert_eq!(fs::read_to_string(&java).unwrap(), SAVED);
                assert_eq!(
                    fs::read_to_string(world.root().join("src/B.kt")).unwrap(),
                    KOTLIN
                );
            }
            no_edit(&mut editor, &java);
        }
    }
}

#[test]
fn editor_transaction_reverses_partial_rejection_of_one_session() {
    let world = project();
    world.write("src/C.java", "class C {}\n");
    trust(&world);
    let mut editor = capable(&world);
    let java = world.root().join("src/A.java");
    let kotlin = world.root().join("src/B.kt");
    open(&mut editor, &java, SAVED);
    open(&mut editor, &kotlin, KOTLIN);
    let script = format!("{MIXED}\ntx.replace('src/C.java', 6, 7, 'Z')");
    let evaluation = world.start_on_root(&cli_args(&script));
    let forward = request(&editor);
    let changes = documents(&forward);
    assert_eq!(changes.len(), 2, "{forward}");
    assert_eq!(changes[0]["textDocument"]["uri"], file_uri(&java));
    assert_eq!(changes[1]["textDocument"]["uri"], file_uri(&kotlin));
    assert!(
        changes
            .iter()
            .all(|edit| edit["textDocument"]["version"] == 1)
    );
    change(&mut editor, &java, 2, "class X {}\n");
    reply(
        &mut editor,
        &forward,
        &json!({"applied": false, "failedChange": 1}),
    );
    let inverse = request(&editor);
    assert_document(&inverse, &java, 2, SAVED);
    change(&mut editor, &java, 3, SAVED);
    reply(&mut editor, &inverse, &json!({"applied": true}));
    status(&output_json(&evaluation.output()), "conflict");
    assert_eq!(fs::read_to_string(&java).unwrap(), SAVED);
    assert_eq!(fs::read_to_string(&kotlin).unwrap(), KOTLIN);
    assert_eq!(
        fs::read_to_string(world.root().join("src/C.java")).unwrap(),
        "class C {}\n"
    );
}

#[test]
fn editor_transaction_refuses_open_resource_operations_and_uncommitted_files() {
    let world = workspace();
    trust(&world);
    let mut editor = capable(&world);
    let java = world.root().join("src/A.java");
    open(&mut editor, &java, EDITED);
    for (script, allow_dirty, reason) in [
        ("tx.delete_file('src/A.java')", true, "resource operation"),
        (
            "tx.replace('src/A.java', 6, 7, 'X')",
            false,
            "version control",
        ),
    ] {
        let mut args = cli_args(script);
        if !allow_dirty {
            args.retain(|arg| *arg != "--allow-dirty");
        }
        let answer = output_json(&world.run_on_root(&args));
        status(&answer, "refused");
        assert!(
            answer["tx"]["error"].as_str().unwrap().contains(reason),
            "{answer}"
        );
        assert_eq!(fs::read_to_string(&java).unwrap(), SAVED);
        assert_refused(&world, &java);
        no_edit(&mut editor, &java);
    }
}

#[test]
fn editor_transaction_preflights_closed_dirty_file() {
    let world = project();
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .current_dir(world.root())
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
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
    trust(&world);
    let mut editor = capable(&world);
    let java = world.root().join("src/A.java");
    world.write("src/B.kt", DISK_CHANGE);
    open(&mut editor, &java, SAVED);
    let mut args = cli_args(MIXED);
    args.retain(|arg| *arg != "--allow-dirty");
    let answer = output_json(&world.run_on_root(&args));
    status(&answer, "refused");
    assert!(
        answer["tx"]["error"].as_str().unwrap().contains("B.kt"),
        "{answer}"
    );
    no_edit(&mut editor, &java);
    assert_eq!(fs::read_to_string(&java).unwrap(), SAVED);
    assert_eq!(
        fs::read_to_string(world.root().join("src/B.kt")).unwrap(),
        DISK_CHANGE
    );
}

#[derive(Clone, Copy)]
enum PeerReply {
    Accept,
    Reject,
    Stale,
    UserChange,
}

fn two_owners(response: PeerReply) {
    let world = project();
    trust(&world);
    let java = world.root().join("src/A.java");
    let mut first = capable(&world);
    open(&mut first, &java, SAVED);
    let mut second = capable(&world);
    open(&mut second, &java, SAVED);
    let evaluation = world.start_on_root(&cli_args(MIXED));
    let forward = request(&first);
    assert_document(&forward, &java, 1, "class X {}\n");
    if matches!(response, PeerReply::Stale) {
        change(&mut second, &java, 2, EDITED);
        no_edit(&mut second, &java);
    }
    change(&mut first, &java, 2, "class X {}\n");
    reply(&mut first, &forward, &json!({"applied": true}));
    let peer = request(&second);
    // Even after the second client changes its document, the request carries
    // the original version, so the client must refuse it.
    assert_document(&peer, &java, 1, "class X {}\n");
    assert_eq!(
        fs::read_to_string(world.root().join("src/B.kt")).unwrap(),
        KOTLIN
    );
    if matches!(response, PeerReply::Accept) {
        change(&mut second, &java, 2, "class X {}\n");
        reply(&mut second, &peer, &json!({"applied": true}));
        status(&output_json(&evaluation.output()), "committed");
        assert_eq!(
            fs::read_to_string(world.root().join("src/B.kt")).unwrap(),
            "class Y\n"
        );
    } else {
        if matches!(response, PeerReply::UserChange) {
            // Receipt of the second request proves the first acceptance completed.
            change(&mut first, &java, 3, "class X { int mine; }\n");
            no_edit(&mut first, &java);
        }
        reply(
            &mut second,
            &peer,
            &json!({"applied": false, "failedChange": 0}),
        );
        if matches!(response, PeerReply::UserChange) {
            status(&output_json(&evaluation.output()), "restore_incomplete");
            assert_eq!(
                fs::read_to_string(world.root().join("src/B.kt")).unwrap(),
                KOTLIN
            );
            assert_eq!(fs::read_to_string(&java).unwrap(), SAVED);
            no_edit(&mut first, &java);
            no_edit(&mut second, &java);
            return;
        }
        let inverse = request(&first);
        assert_document(&inverse, &java, 2, SAVED);
        change(&mut first, &java, 3, SAVED);
        reply(&mut first, &inverse, &json!({"applied": true}));
        status(&output_json(&evaluation.output()), "conflict");
        assert_eq!(
            fs::read_to_string(world.root().join("src/B.kt")).unwrap(),
            KOTLIN
        );
    }
    assert_eq!(fs::read_to_string(&java).unwrap(), SAVED);
    no_edit(&mut first, &java);
    no_edit(&mut second, &java);
}

#[test]
fn editor_transaction_updates_both_owners_of_equal_text() {
    two_owners(PeerReply::Accept);
}
#[test]
fn editor_transaction_reverses_an_earlier_accepted_session() {
    two_owners(PeerReply::Reject);
}
#[test]
fn editor_transaction_pins_the_second_owners_version() {
    two_owners(PeerReply::Stale);
}
#[test]
fn editor_transaction_preserves_a_user_edit_after_first_acceptance() {
    two_owners(PeerReply::UserChange);
}

#[test]
fn editor_transaction_refuses_differing_owner_text() {
    let world = project();
    trust(&world);
    let java = world.root().join("src/A.java");
    let mut first = capable(&world);
    let mut second = capable(&world);
    open(&mut first, &java, EDITED);
    open(&mut second, &java, "class A { int other; }\n");
    let answer = output_json(&world.run_on_root(&cli_args(MIXED)));
    status(&answer, "conflict");
    assert!(
        answer["tx"]["error"]
            .as_str()
            .unwrap()
            .contains("different text"),
        "{answer}"
    );
    no_edit(&mut first, &java);
    no_edit(&mut second, &java);
    assert_eq!(fs::read_to_string(&java).unwrap(), SAVED);
    assert_eq!(
        fs::read_to_string(world.root().join("src/B.kt")).unwrap(),
        KOTLIN
    );
}

#[test]
fn editor_transaction_refuses_independent_unsaved_buffer_before_editor_edit() {
    let world = project();
    trust(&world);
    let mut attached = capable(&world);
    let java = world.root().join("src/A.java");
    let kotlin = world.root().join("src/B.kt");
    open(&mut attached, &java, EDITED);
    let mut command = world.vlie();
    command.env("VLIE_TEST_ANOTHER_ENVIRONMENT", "1");
    let mut worker = LspClient::start(command);
    worker.initialize(world.root(), &Value::Null);
    open(&mut worker, &kotlin, DISK_CHANGE);
    let answer = output_json(&world.run_on_root(&cli_args(MIXED)));
    status(&answer, "refused");
    assert!(
        answer["tx"]["error"].as_str().unwrap().contains("B.kt"),
        "{answer}"
    );
    no_edit(&mut attached, &java);
    no_edit(&mut worker, &kotlin);
    assert_eq!(fs::read_to_string(&java).unwrap(), SAVED);
    assert_eq!(fs::read_to_string(&kotlin).unwrap(), KOTLIN);
}
