// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The atomic disk writer against editors with unsaved buffers on a daemon of
//! the test's own (`REQ-0650`, `SPC-0350`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use vlie_core::ContentHash;
use vlie_ipc::Endpoint;
use vlie_testsuite::{EndToEnd, LspClient, file_uri};
use vlie_workspace_writes::write::{
    FileCreate, FileReplacement, WriteBatch, WriteError, WriteOptions, write_batch,
};
use vlied_edit_commands::editor_session::unsaved_buffers;

mod transactions;

const SAVED: &str = "class A {}\n";
const EDITED: &str = "class A { int unsaved; }\n";
const WRITTEN: &str = "class A { int written; }\n";

fn workspace() -> EndToEnd {
    EndToEnd::new(crate::vlie_bin(), &[("src/A.java", SAVED)])
}

/// Write `batch` as the engine does, asking the daemon of `world`.
fn write(world: &EndToEnd, batch: &WriteBatch) -> Result<(), WriteError> {
    let endpoint = Endpoint::in_directory(vlie::BUILD_ID, world.daemon_directory())
        .expect("the daemon's endpoint");
    let options = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    write_batch(world.root(), batch, &options, |paths| {
        unsaved_buffers(&endpoint, paths)
    })
    .map(drop)
}

fn replacement(path: &Path) -> WriteBatch {
    WriteBatch {
        replacements: vec![FileReplacement::new(path, ContentHash::of(SAVED), WRITTEN)],
        ..WriteBatch::default()
    }
}

/// Open `path` with `text`, and wait until the server has taken it.
fn open(editor: &mut LspClient, path: &Path, text: &str) {
    let language = if path.extension().is_some_and(|extension| extension == "kt") {
        "kotlin"
    } else {
        "java"
    };
    editor.send(&json!({
        "jsonrpc": "2.0", "method": "textDocument/didOpen",
        "params": {"textDocument": {
            "uri": file_uri(path), "languageId": language, "version": 1, "text": text
        }}
    }));
    // A request behind the notification is answered after it was handled.
    editor.send(&json!({
        "jsonrpc": "2.0", "id": "opened", "method": "textDocument/documentSymbol",
        "params": {"textDocument": {"uri": file_uri(path)}}
    }));
    let _ = editor.receive_until(|message| message["id"] == "opened");
}

fn assert_refused(world: &EndToEnd, path: &Path) {
    let refused = write(world, &replacement(path)).expect_err("the buffer is unsaved");
    let message = refused.to_string();
    assert!(
        matches!(refused, WriteError::UnsavedBuffers { .. }),
        "{message}"
    );
    assert!(message.contains(&path.display().to_string()), "{message}");
    assert!(
        message.contains("the language server session of an editor"),
        "{message}"
    );
    assert!(
        message.contains(&world.root().display().to_string()),
        "{message}"
    );
    assert_eq!(fs::read_to_string(path).expect("kept"), SAVED);
}

/// The write succeeds once the daemon has dropped the closed session.
fn assert_written_after_disconnect(world: &EndToEnd, mut editor: LspClient, path: &Path) {
    editor.close_input();
    let _ = editor.exit_code();
    let deadline = Instant::now() + Duration::from_secs(20);
    while let Err(refused) = write(world, &replacement(path)) {
        assert!(Instant::now() < deadline, "still refused: {refused}");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(fs::read_to_string(path).expect("written"), WRITTEN);
}

fn session_kinds(world: &EndToEnd) -> Vec<Value> {
    world
        .sessions()
        .as_array()
        .expect("a list of sessions")
        .iter()
        .map(|session| session["kind"].clone())
        .collect()
}

#[test]
fn a_write_under_an_unsaved_buffer_is_refused_until_the_editor_leaves() {
    let world = workspace();
    let path: PathBuf = world.root().join("src/A.java");
    let mut editor = world.editor();

    open(&mut editor, &path, SAVED);
    write(&world, &replacement(&path)).expect("a saved buffer refuses nothing");
    fs::write(&path, SAVED).expect("restored");

    editor.send(&json!({
        "jsonrpc": "2.0", "method": "textDocument/didChange",
        "params": {
            "textDocument": {"uri": file_uri(&path), "version": 2},
            "contentChanges": [{"text": EDITED}]
        }
    }));
    editor.send(&json!({
        "jsonrpc": "2.0", "id": "changed", "method": "textDocument/documentSymbol",
        "params": {"textDocument": {"uri": file_uri(&path)}}
    }));
    let _ = editor.receive_until(|message| message["id"] == "changed");
    assert_eq!(
        session_kinds(&world),
        ["lsp"],
        "the daemon serves it itself"
    );
    assert_refused(&world, &path);

    // A buffer of a file that doesn't exist yet holds its path too.
    let new = world.root().join("src/B.java");
    open(&mut editor, &new, "class B {}\n");
    let batch = WriteBatch {
        creates: vec![FileCreate::new(&new, "class B { int written; }\n")],
        ..WriteBatch::default()
    };
    let refused = write(&world, &batch).expect_err("the new buffer is unsaved");
    assert!(
        matches!(refused, WriteError::UnsavedBuffers { .. }),
        "{refused}"
    );
    assert!(!new.exists());

    assert_written_after_disconnect(&world, editor, &path);
}

/// A language server whose environment differs from the daemon's runs in a
/// worker, which answers for its own buffers.
#[test]
fn a_write_under_an_unsaved_buffer_of_a_worker_session_is_refused() {
    let world = workspace();
    let path = world.root().join("src/A.java");
    // Starts the daemon in the plain environment.
    let first = world.editor();
    let mut other = world.vlie();
    other.env("VLIE_TEST_ANOTHER_ENVIRONMENT", "1");
    let mut editor = LspClient::start(other);
    editor.initialize(world.root(), &Value::Null);

    open(&mut editor, &path, EDITED);
    assert_refused(&world, &path);

    assert_written_after_disconnect(&world, editor, &path);
    drop(first);
}

#[test]
fn a_write_passes_when_no_daemon_runs() {
    let world = workspace();
    let path = world.root().join("src/A.java");

    write(&world, &replacement(&path)).expect("no daemon holds a buffer");

    assert_eq!(fs::read_to_string(&path).expect("written"), WRITTEN);
}

/// An editor with no folders holds its buffers like any other, and is named by
/// what it says of itself.
#[test]
fn a_write_under_an_unsaved_buffer_of_a_folderless_editor_is_refused() {
    let world = workspace();
    let path = world.root().join("src/A.java");
    let mut editor = LspClient::start(world.vlie());
    editor.send(&json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "processId": std::process::id(), "rootUri": null, "capabilities": {},
            "clientInfo": {"name": "Scratch"}
        }
    }));
    let _ = editor.receive_until(|message| message["id"] == 1);
    editor.send(&json!({"jsonrpc": "2.0", "method": "initialized", "params": {}}));
    open(&mut editor, &path, EDITED);

    let refused = write(&world, &replacement(&path))
        .expect_err("the buffer is unsaved")
        .to_string();

    let session = format!("Scratch (process {})", std::process::id());
    assert!(refused.contains(&session), "{refused}");
    assert_written_after_disconnect(&world, editor, &path);
}

/// Each connection's buffer counts on its own on a shared workspace.
#[test]
fn a_write_is_refused_while_any_editor_of_a_workspace_holds_an_unsaved_buffer() {
    let world = workspace();
    let path = world.root().join("src/A.java");
    let mut first = world.editor();
    let mut second = world.editor();
    open(&mut first, &path, EDITED);
    open(&mut second, &path, "class A { int other; }\n");

    let both = write(&world, &replacement(&path))
        .expect_err("two buffers are unsaved")
        .to_string();
    assert_eq!(both.matches("is modified in").count(), 2, "{both}");

    first.close_input();
    let _ = first.exit_code();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let one = write(&world, &replacement(&path))
            .expect_err("the second buffer is unsaved")
            .to_string();
        if one.matches("is modified in").count() == 1 {
            break;
        }
        assert!(Instant::now() < deadline, "still two: {one}");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(fs::read_to_string(&path).expect("kept"), SAVED);

    assert_written_after_disconnect(&world, second, &path);
}

#[test]
fn a_transform_apply_refuses_an_unsaved_source_even_with_allow_dirty() {
    let world = workspace();
    let path = world.root().join("src/A.java");
    let mut editor = world.editor();
    open(&mut editor, &path, EDITED);

    let scripts = tempfile::tempdir().unwrap();
    let script = scripts.path().join("rename.star");
    fs::write(
        &script,
        "ctx.edits.rename(ctx.find('A').items[0], 'B')\nctx.edits",
    )
    .unwrap();
    let refused = world
        .vlie()
        .args([
            "run",
            script.to_str().unwrap(),
            "--apply",
            "--allow-dirty",
            "--no-sync",
            "--root",
        ])
        .arg(world.root())
        .output()
        .unwrap();
    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(2), "{message}");
    assert!(message.contains("unsaved editor changes"), "{message}");
    assert_eq!(fs::read_to_string(&path).unwrap(), SAVED);
    assert!(!world.root().join("src/B.java").exists());
}

#[test]
fn a_refactor_apply_refuses_an_unsaved_source_even_with_allow_dirty() {
    let source = "class Calc { int compute() { return 12 + 30; } }\n";
    let world = EndToEnd::new(crate::vlie_bin(), &[("src/Calc.java", source)]);
    let path = world.root().join("src/Calc.java");
    let mut editor = world.editor();
    open(&mut editor, &path, &format!("{source}// unsaved\n"));
    let start = source.find("12 + 30").expect("the expression") + 1;
    let target = format!("{}:1:{start}-1:{}", path.display(), start + 7);

    let refused = world
        .vlie()
        .args([
            "refactor",
            "extract-local-variable",
            &target,
            "--apply",
            "--allow-dirty",
            "--no-sync",
            "--root",
        ])
        .arg(world.root())
        .output()
        .unwrap();

    let message = String::from_utf8_lossy(&refused.stderr);
    assert_eq!(refused.status.code(), Some(2), "{message}");
    assert!(message.contains("unsaved editor changes"), "{message}");
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
}
