// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One project behind a proxy with a private repository, synced from a
//! terminal whose shell has the build's variables and then from an editor
//! started without them, whose settings name an environment file (REQ-1140,
//! REQ-1145). Nothing either of them printed, sent, logged or wrote holds a
//! credential.

#[path = "../../../vlie-sync-dispatch-tests/tests/it/private_network/fixture.rs"]
mod fixture;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use vlie_test_support::lacks;
use vlie_testsuite::{LspClient, RuntimeDir};

use self::fixture::{
    Network, PROXY_PASSWORD, REPOSITORY_PASSWORD, SECRETS, WRONG_PASSWORD, gradle_files, java_home,
    maven_pom, on_path,
};

/// How long the next message of a sync may take: a real build on a loaded
/// machine says nothing for minutes.
const BUILD_BOUND: Duration = Duration::from_secs(1200);

/// The lines of an environment file that sets `variables`.
fn environment_file(variables: &[(&str, String)]) -> String {
    variables
        .iter()
        .map(|(name, value)| format!("export {name}=\"{value}\"\n"))
        .collect()
}

/// A project, the daemon its clients share, and all they have said.
struct Desk {
    runtime: RuntimeDir,
    project: tempfile::TempDir,
    said: String,
}

impl Desk {
    fn new(files: &[(&str, String)]) -> Self {
        let project = tempfile::tempdir().expect("fixture");
        let desk = Self {
            runtime: RuntimeDir::new(),
            project,
            said: String::new(),
        };
        for (path, text) in files {
            desk.write(path, text);
        }
        desk
    }

    fn root(&self) -> PathBuf {
        self.project.path().canonicalize().expect("the project")
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.project.path().join(path);
        fs::create_dir_all(path.parent().expect("fixture")).expect("fixture");
        fs::write(path, text).expect("fixture");
    }

    fn configure(&self, command: &mut Command) {
        self.runtime.configure(command);
        command
            .env("VLIE_DAEMON_IDLE_SECS", "5")
            .env("VLIE_LOG", "debug");
    }

    /// `vlie sync` from a shell that exports `variables`, and the jars of the
    /// model it left.
    fn terminal(&mut self, variables: &[(&str, String)]) -> BTreeSet<String> {
        let mut command = Command::new(crate::vlie_bin());
        self.configure(&mut command);
        let output = command
            .envs(variables.iter().map(|(name, value)| (name, value)))
            .args(["sync", "--trust", "--project-dir"])
            .arg(self.root())
            .output()
            .expect("vlie runs");
        self.said += &String::from_utf8_lossy(&output.stdout);
        self.said += &String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{}", self.said);
        self.jars()
    }

    /// An editor started from the desktop: the system's variables and none of
    /// the shell's. It syncs without asking.
    fn editor(&mut self) -> LspClient {
        let mut command = Command::new(crate::vlie_bin());
        command.env_clear();
        for name in ["PATH", "HOME", "TMPDIR"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        self.configure(&mut command);
        let log = File::create(self.runtime.path().join("editor.log")).expect("fixture");
        let mut editor = LspClient::start_with_stderr(command, Stdio::from(log));
        editor.initialize_with_capabilities(
            &self.root(),
            &Value::Null,
            &json!({"workspace": {"configuration": true}, "window": {"workDoneProgress": true}}),
        );
        editor
    }

    /// Reads the editor's messages, answering the server's requests, until one
    /// `matches`.
    fn until(&mut self, editor: &mut LspClient, matches: impl Fn(&Value) -> bool) {
        loop {
            let message = editor.receive_within(BUILD_BOUND);
            self.said += &message.to_string();
            self.said.push('\n');
            if message["id"].is_null() || message["method"].is_null() {
                if matches(&message) {
                    return;
                }
                continue;
            }
            let result = if message["method"] == "workspace/configuration" {
                let settings = json!({
                    "sync": "automatic",
                    "syncEnvironmentFile": "sync.env",
                    "captureBuildDiagnostics": false,
                });
                let folders = message["params"]["items"].as_array().map_or(0, Vec::len);
                Value::Array(vec![settings; folders])
            } else {
                Value::Null
            };
            editor.send(&json!({"jsonrpc": "2.0", "id": message["id"], "result": result}));
        }
    }

    /// The jars the model names, by file name.
    fn jars(&self) -> BTreeSet<String> {
        fn collect(value: &Value, jars: &mut BTreeSet<String>) {
            match value {
                Value::String(text) if text.ends_with(".jar") => {
                    jars.extend(
                        Path::new(text)
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned()),
                    );
                }
                Value::Array(items) => items.iter().for_each(|item| collect(item, jars)),
                Value::Object(fields) => fields.values().for_each(|item| collect(item, jars)),
                _ => {}
            }
        }
        let text = fs::read_to_string(self.root().join(".vlie/project.json")).expect("a model");
        let mut jars = BTreeSet::new();
        collect(&serde_json::from_str(&text).expect("JSON"), &mut jars);
        jars
    }

    /// REQ-1140: no credential in what the clients printed or received, in
    /// any log of the daemon or the editor, or in any file of the workspace's
    /// records.
    fn keeps_secrets(&self) {
        let mut said = self.said.clone();
        let mut dirs = vec![self.runtime.path().to_path_buf(), self.root().join(".vlie")];
        let mut logs = 0;
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.is_file() {
                    logs += usize::from(path.extension().is_some_and(|ext| ext == "log"));
                    said += &String::from_utf8_lossy(&fs::read(path).unwrap_or_default());
                }
            }
        }
        assert!(logs >= 2, "the daemon's log and the editor's are read");
        for secret in SECRETS {
            assert!(!said.contains(secret), "{secret} was said");
        }
    }
}

fn sync_ended(message: &Value) -> bool {
    message["method"] == "$/progress"
        && message["params"]["value"]["kind"] == "end"
        && ["Synced", "Failed"]
            .iter()
            .any(|end| message["params"]["value"]["message"] == *end)
}

fn logged(message: &Value, text: &str) -> bool {
    message["method"] == "window/logMessage"
        && message["params"]["message"]
            .as_str()
            .is_some_and(|line| line.contains(text))
}

/// Syncs `desk` from the terminal, then from an editor whose first sync has a
/// wrong repository password and whose second has the right one. `settings`
/// writes the build tool's own settings with a repository password, and
/// `shell` gives the variables a shell would export.
fn both_clients_sync(
    mut desk: Desk,
    settings: impl Fn(&str),
    shell: impl Fn() -> Vec<(&'static str, String)>,
) {
    settings(REPOSITORY_PASSWORD);
    let terminal = desk.terminal(&shell());
    assert!(terminal.contains("lib-1.0.jar"), "{terminal:?}");
    fs::remove_file(desk.root().join(".vlie/project.json")).expect("fixture");

    settings(WRONG_PASSWORD);
    desk.write("sync.env", &environment_file(&shell()));
    let mut editor = desk.editor();
    // The failure is logged when the sync ends.
    desk.until(&mut editor, sync_ended);
    if !desk.said.contains("the credentials were refused") {
        desk.until(&mut editor, |message| {
            logged(message, "the credentials were refused")
        });
    }

    settings(REPOSITORY_PASSWORD);
    desk.write("sync.env", &environment_file(&shell()));
    editor.send(&json!({
        "jsonrpc": "2.0", "id": 100, "method": "workspace/executeCommand",
        "params": {"command": "vlie.sync"}
    }));
    desk.until(&mut editor, sync_ended);
    assert_eq!(desk.jars(), terminal, "{}", desk.said);
    desk.keeps_secrets();
}

#[test]
fn maven_syncs_alike_from_a_terminal_and_an_editor() {
    let java = java_home();
    if lacks("a JDK", java.is_some()) || lacks("mvn on PATH", on_path("mvn").is_some()) {
        return;
    }
    let network = Network::start(&java.expect("a JDK"));
    let desk = Desk::new(&[("pom.xml", maven_pom("1.0"))]);
    both_clients_sync(
        desk,
        |password| network.write_maven_settings(PROXY_PASSWORD, password),
        || {
            let mut variables = network.maven_variables(true);
            variables.push(network.proxy_variable());
            variables
        },
    );
}

#[test]
fn gradle_syncs_alike_from_a_terminal_and_an_editor() {
    let java = java_home();
    if lacks("a JDK", java.is_some()) || lacks("gradle on PATH", on_path("gradle").is_some()) {
        return;
    }
    let network = Network::start(&java.expect("a JDK"));
    let desk = Desk::new(&gradle_files());
    both_clients_sync(
        desk,
        |password| network.write_gradle_settings(PROXY_PASSWORD, password, true),
        || {
            let mut variables = network.gradle_variables();
            variables.push(network.proxy_variable());
            variables
        },
    );
}
