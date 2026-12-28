// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Two installed builds serving the same workspace during an upgrade.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use heed::types::Bytes;
use serde_json::{Value, json};
use vlie_store::Table;

use super::mcp::mcp;
use super::{Home, assert_checked, check, eventually, is_running, project};
use vlie_testsuite::{LspClient, file_uri};

fn build_id(client: &Path) -> String {
    let engine = client.with_file_name(format!("vlied{}", std::env::consts::EXE_SUFFIX));
    let output = Command::new(engine).arg("--build-id").output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn status(mut command: Command) -> Value {
    let output = command
        .args(["daemon", "status", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn pid(command: Command) -> u32 {
    status(command)["pid"].as_u64().unwrap().try_into().unwrap()
}

fn indexed(server: &LspClient) {
    server.receive_until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"]
                .as_str()
                .is_some_and(|text| text.starts_with("indexed "))
    });
}

fn collected(server: &LspClient) {
    server.receive_until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished"
    });
}

fn assert_editor_answers(server: &mut LspClient) {
    server.send(&json!({"jsonrpc":"2.0","id":7,"method":"vlie/metrics"}));
    let answer = server.receive_until(|message| message["id"] == 7);
    assert_eq!(answer["result"]["availability"], "FullSemantic", "{answer}");
    server
        .send(&json!({"jsonrpc":"2.0","id":9,"method":"workspace/symbol","params":{"query":"A"}}));
    let answer = server.receive_until(|message| message["id"] == 9);
    assert!(
        answer["result"]
            .as_array()
            .unwrap()
            .iter()
            .any(|symbol| symbol["name"] == "A"),
        "{answer}"
    );
}

fn detach(server: &mut LspClient) {
    server.send(&json!({"jsonrpc":"2.0","id":8,"method":"shutdown"}));
    server.receive_until(|message| message["id"] == 8);
    server.send(&json!({"jsonrpc":"2.0","method":"exit"}));
    assert_eq!(server.exit_code(), 0);
}

/// Read actual committed workspace entries without asking either format's
/// store implementation to validate or initialize the other format.
fn item_trees(format: &Path) -> Vec<(Vec<u8>, Vec<u8>)> {
    let lease = std::fs::File::options()
        .read(true)
        .write(true)
        .open(format.join("recovery.lock"))
        .unwrap();
    lease.try_lock_shared().unwrap();
    let mut options = heed::EnvOpenOptions::new();
    options.max_dbs(Table::ALL.len() as u32 + 1);
    // SAFETY: this is a read-only LMDB handle. The recovery lease rules out
    // replacement of the environment and all writers use LMDB transactions.
    let env = unsafe { options.flags(heed::EnvFlags::READ_ONLY).open(format) }.unwrap();
    let table = env
        .open_databases_and_commit(env.read_txn().unwrap(), |opener, txn| {
            let table = opener.open_database::<Bytes, Bytes>(txn, Some(Table::ItemTree.name()))?;
            Ok::<_, heed::Error>(heed::CommitOrAbort::<_, ()>::Commit(table.unwrap()))
        })
        .unwrap()
        .unwrap_commit();
    let txn = env.read_txn().unwrap();
    let entries: Vec<_> = table
        .iter(&txn)
        .unwrap()
        .map(|entry| {
            let (key, value) = entry.unwrap();
            (key.to_vec(), value.to_vec())
        })
        .collect();
    assert!(
        !entries.is_empty(),
        "{} has no item trees",
        format.display()
    );
    entries
}

/// Both builds take and release the same sync lock, even on a failed sync.
/// A source-only fixture makes the resync fail without invoking a build tool.
fn sync_lock_released(root: &Path, commands: [Command; 2], logs: [&Path; 2]) {
    let lock_dir = root.join(".vlie");
    std::fs::create_dir_all(&lock_dir).unwrap();
    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_dir.join("sync.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let count = |log: &Path| {
        std::fs::read_to_string(log)
            .unwrap()
            .matches("runs a command call")
            .count()
    };
    let before = logs.map(count);
    let mut calls = commands.map(|mut command| {
        command
            .args(["sync", "--resync", "--offline", "--project-dir"])
            .arg(root)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    });
    eventually("both sync calls reach their daemon", || {
        logs.iter()
            .zip(before)
            .all(|(log, before)| count(log) == before + 1)
    });
    for child in &mut calls {
        assert!(child.try_wait().unwrap().is_none());
    }
    lock.unlock().unwrap();
    for mut child in calls {
        eventually("sync releases its workspace lock", || {
            child.try_wait().unwrap().is_some()
        });
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("no Maven, Gradle, or Bazel build found"),
            "{output:?}"
        );
    }
    lock.try_lock().unwrap();
}

/// REQ-0768, REQ-0772, REQ-0773: old and new builds share a workspace.
/// The platform workflow supplies a separately compiled alternate build.
#[test]
fn daemon_upgrade_coexistence() {
    let old = PathBuf::from(std::env::var_os("VLIE_TEST_OLD_CLIENT").expect("alternate client"))
        .canonicalize()
        .unwrap();
    let new = PathBuf::from(crate::vlie_bin());
    let old_id = build_id(&old);
    let new_id = build_id(&new);
    assert_ne!(old_id, new_id);
    assert_ne!(
        old_id.rsplit_once(".store").unwrap().1,
        new_id.rsplit_once(".store").unwrap().1
    );
    let home = Home::idle_after(Some("2"));
    let old_command = || home.configured(&old);
    let new_command = || {
        let mut command = home.configured(&new);
        command.env("VLIE_DAEMON_IDLE_SECS", "600");
        command
    };
    let workspace = project();
    let root = workspace.path().canonicalize().unwrap();
    assert!(
        old_command()
            .args(["--no-daemon", "trust", "--grant"])
            .arg(&root)
            .status()
            .unwrap()
            .success()
    );
    let key = vlie_common::ContentHash::of_bytes(root.as_os_str().as_encoded_bytes());
    let cache = home.dir.path().join("cache/vlie");
    let lock_dir = cache.join("usage-collection");
    std::fs::create_dir_all(&lock_dir).unwrap();
    let permit = std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_dir.join(format!("{key}.lock")))
        .unwrap();

    let mut editor = LspClient::start(old_command());
    editor.initialize(&root, &Value::Null);
    indexed(&editor);
    collected(&editor);
    let format_dir = |id: &str| format!("format-{}", id.rsplit_once(".store").unwrap().1);
    // `repos/<repository group>/<salt>/format-<N>`, which the two builds
    // differ in only by the format.
    let old_data = std::fs::read_dir(cache.join("repos"))
        .unwrap()
        .flatten()
        .filter_map(|group| std::fs::read_dir(group.path()).ok())
        .flat_map(|salts| salts.flatten())
        .map(|salt| salt.path().join(format_dir(&old_id)))
        .find(|path| path.join("data.mdb").is_file())
        .expect("old workspace store");
    let old_entries = item_trees(&old_data);
    // Schedule another collection of the saved text while the real workspace
    // permit is held, then start the new build on the same workspace.
    permit.try_lock().unwrap();
    editor.send(
        &json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
        "textDocument":{"uri":file_uri(&root.join("A.java")),"languageId":"java",
        "version":1,"text":"class   A {}\n"}}}),
    );
    let old_pid = pid(old_command());
    let old_endpoint = vlie_ipc::Endpoint::in_directory(&old_id, home.dir.path()).unwrap();
    let new_endpoint = vlie_ipc::Endpoint::in_directory(&new_id, home.dir.path()).unwrap();
    let checked = check(new_command(), &root);
    assert_checked(&checked);
    assert!(
        String::from_utf8_lossy(&checked.stdout).contains("J01004"),
        "{checked:?}"
    );
    let new_pid = pid(new_command());
    assert_ne!(old_pid, new_pid);
    let old_log_path = PathBuf::from(status(old_command())["log"].as_str().unwrap());
    let new_log_path = PathBuf::from(status(new_command())["log"].as_str().unwrap());
    assert_ne!(old_log_path, new_log_path);
    let new_log = || std::fs::read_to_string(&new_log_path).unwrap();
    let before_mcp = new_log().matches("runs a command call").count();
    assert_eq!(before_mcp, 1);
    mcp(new_command(), &root);
    assert_eq!(
        new_log().matches("runs a command call").count(),
        before_mcp + 1
    );
    let mut agent_editor = LspClient::start(new_command());
    agent_editor.initialize(&root, &Value::Null);
    indexed(&agent_editor);
    for server in [&mut editor, &mut agent_editor] {
        server.send(&json!({"jsonrpc":"2.0","id":7,"method":"vlie/metrics"}));
        let answer = server.receive_until(|message| {
            assert_ne!(message["params"]["message"], "usage collection finished");
            message["id"] == 7
        });
        assert_eq!(answer["result"]["availability"], "FullSemantic", "{answer}");
    }
    assert_eq!(item_trees(&old_data), old_entries);
    drop(permit);
    collected(&editor);
    collected(&agent_editor);
    assert_editor_answers(&mut editor);
    assert_editor_answers(&mut agent_editor);
    assert_eq!(pid(old_command()), old_pid);
    assert_eq!(pid(new_command()), new_pid);
    assert_ne!(old_endpoint.lock_path(), new_endpoint.lock_path());
    assert!(old_endpoint.lock_path().exists());
    assert!(new_endpoint.lock_path().exists());
    let new_data = old_data.with_file_name(format_dir(&new_id));
    sync_lock_released(
        &root,
        [old_command(), new_command()],
        [&old_log_path, &new_log_path],
    );
    let new_entries = item_trees(&new_data);
    assert_checked(&check(new_command(), &root));
    assert_eq!(item_trees(&old_data), old_entries);
    detach(&mut editor);
    eventually("old daemon retires", || !is_running(old_pid));
    assert!(
        new_command()
            .args(["daemon", "gc"])
            .status()
            .unwrap()
            .success()
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    assert_eq!(
        runtime.block_on(old_endpoint.probe()).unwrap(),
        vlie_ipc::EndpointState::Absent
    );
    assert_eq!(
        runtime.block_on(new_endpoint.probe()).unwrap(),
        vlie_ipc::EndpointState::Live
    );
    assert_eq!(pid(new_command()), new_pid);
    assert_editor_answers(&mut agent_editor);
    assert_eq!(item_trees(&old_data), old_entries);
    assert_eq!(item_trees(&new_data), new_entries);
    detach(&mut agent_editor);
}
