// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripts on the workspace of an editor whose language server runs in this
//! process, so a test edits at a known point of a run.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};
use vlie_common::scheduler::Scheduler;
use vlie_lsp::session::WorkspaceActor;
use vlie_script::{Arguments, Attached, Script};

use super::*;
use crate::CallCancellation;

mod gate;

/// How long an answer may take on a busy machine.
const PATIENCE: Duration = Duration::from_secs(60);

/// A script that ends once the workspace has a type named `Renamed`.
const WAITS: &str = "def run():
    for _ in range(1000000000):
        if workspace.find('Renamed').total:
            return [d.name for f in workspace.files().items for d in f.declarations()]
run()";

/// An editor with some folders open, and its connection.
struct Editor {
    endpoint: Arc<SessionEndpoint>,
    runtime: tokio::runtime::Runtime,
    input: DuplexStream,
    /// The version of the document the editor has open.
    version: u32,
    _state: tempfile::TempDir,
}

impl Editor {
    /// Opens `folders` and waits until the workspace is indexed and its
    /// background work ends, which would otherwise change the revision a
    /// staging run reads.
    fn open(folders: &[&Path]) -> Self {
        let editor = Self::connect(folders);
        if let Some(root) = folders.first() {
            settle(&editor.endpoint, root);
        }
        editor
    }

    /// Starts the editor connection and sends initialization. A test that
    /// holds background work back can release it before waiting for readiness.
    fn connect(folders: &[&Path]) -> Self {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let state = tempfile::tempdir().unwrap();
        let (input, server_input) = tokio::io::duplex(1 << 16);
        let (server_output, mut output) = tokio::io::duplex(1 << 16);
        let endpoint = SessionEndpoint::new(|endpoint, _, _| {
            if endpoint.attached_actor().is_none() {
                endpoint.set_actor(WorkspaceActor::new().unwrap());
            }
            Ok(())
        });
        let (attached, handle) = (Arc::clone(&endpoint), runtime.handle().clone());
        let directory = state.path().to_path_buf();
        std::thread::Builder::new()
            .stack_size(vlie_common::depth::stack_size())
            .spawn(move || {
                vlie_lsp::serve_scoped(
                    server_input,
                    server_output,
                    &vlie_lsp::logging::Scope::new(std::io::sink()),
                    &Scheduler::new(2, 1).unwrap(),
                    &handle,
                    std::future::pending(),
                    |state| {
                        state.set_workspace_cache_dir(directory.join("cache"));
                        state.set_trust_config_dir(Some(directory));
                        attached.attach(state);
                    },
                )
            })
            .unwrap();
        // No test reads what the server says.
        runtime.spawn(async move {
            let mut buffer = [0; 1 << 12];
            while matches!(output.read(&mut buffer).await, Ok(1..)) {}
        });
        let mut editor = Self {
            endpoint,
            runtime,
            input,
            version: 0,
            _state: state,
        };
        let folders: Vec<_> = folders
            .iter()
            .map(|path| json!({"uri": vlie_lsp::uri::from_path(path), "name": "folder"}))
            .collect();
        editor.send(&json!({"id": 1, "method": "initialize", "params": {
            "processId": null, "capabilities": {}, "workspaceFolders": folders}}));
        editor.send(&json!({"method": "initialized", "params": {}}));
        editor
    }

    fn send(&mut self, message: &Value) {
        let mut message = message.clone();
        message["jsonrpc"] = json!("2.0");
        let body = message.to_string();
        let frame = format!("Content-Length: {}\r\n\r\n{body}", body.len());
        self.runtime
            .block_on(self.input.write_all(frame.as_bytes()))
            .unwrap();
    }

    /// Gives `file` the unsaved text `text`.
    fn edit(&mut self, file: &Path, text: &str) {
        self.version += 1;
        let (uri, version) = (vlie_lsp::uri::from_path(file), self.version);
        self.send(&if version == 1 {
            json!({"method": "textDocument/didOpen", "params": {"textDocument":
                {"uri": uri, "languageId": "java", "version": version, "text": text}}})
        } else {
            json!({"method": "textDocument/didChange", "params": {
                "textDocument": {"uri": uri, "version": version},
                "contentChanges": [{"text": text}]}})
        });
    }

    /// Waits until the editor's own database has `text` for `file` and usage
    /// collection has settled. Its result can change the revision after the
    /// text arrives, so wait for both before starting a script.
    fn has_applied(&self, root: &Path, file: &Path, text: &str) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let endpoint = Arc::clone(&self.endpoint);
            let (send, receive) = mpsc::channel();
            let (root, file) = (root.to_path_buf(), file.to_path_buf());
            // A turn behind a write that waits for a snapshot never comes.
            std::thread::spawn(move || {
                let snapshot = endpoint.call(root, &Arc::default(), |state| {
                    let snapshot = state
                        .command_snapshot(TextSource::Overlay, None, Isolation::Shared)
                        .ok()?;
                    state.usage_collection_ready().then_some(snapshot)
                });
                let found = snapshot.ok().flatten().and_then(|snapshot| {
                    let id = snapshot
                        .vfs
                        .all_files()
                        .find(|&id| snapshot.vfs.file_path(id) == file)?;
                    let source = snapshot.db.lookup_file(id)?;
                    Some(source.content(&snapshot.db).to_string())
                });
                drop(send.send(found));
            });
            let found = receive
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("the editor's workspace takes the edit and settles usage collection");
            if found.as_deref() == Some(text) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The revision of the editor's database.
    fn revision(&self, root: &Path) -> u64 {
        self.endpoint
            .call(
                root.to_path_buf(),
                &Arc::<CallCancellation>::default(),
                |state| state.command_snapshot(TextSource::Overlay, None, Isolation::Shared),
            )
            .unwrap()
            .unwrap()
            .revision
    }
}

/// Waits until the editor's own background work ends, so only what a test
/// starts reads or changes the workspace.
fn settle(endpoint: &SessionEndpoint, root: &Path) {
    let mut quiet = 0;
    while quiet < 30 {
        // A call gets no turn until the editor has indexed its folder.
        let busy = endpoint.call(root.to_path_buf(), &Arc::default(), |state| {
            state.has_background_work()
        });
        quiet = if matches!(busy, Ok(false)) {
            quiet + 1
        } else {
            0
        };
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A folder with one saved Java file, and a budget no test passes.
fn folder() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let file = root.join("A.java");
    std::fs::write(&file, "class Saved {}").unwrap();
    std::fs::write(
        root.join(".vlie.toml"),
        "[starlark]\nscript_ticks = 1000000000\nscript_deadline_seconds = 600\n",
    )
    .unwrap();
    (dir, root, file)
}

fn run(
    endpoint: &Arc<SessionEndpoint>,
    root: &Path,
    source: TextSource,
    script: &str,
    on_start: &mut dyn FnMut(RunSource),
) -> Result<EditorRun, OpenError> {
    let call = ScriptCall {
        script: &Script::text("inline", script),
        arguments: Arguments::Text(&[]),
        ticks: None,
        attached: Attached::Nothing,
        cancelled: &AtomicBool::new(false),
    };
    run_script_with_editor(endpoint, root, source, call, &mut |_| {}, on_start)
}

/// A staging test must wait for the initial usage collection as well as
/// indexing. Its delivery can change the revision without an editor edit.
#[test]
fn editor_readiness_waits_for_initial_usage_collection() {
    let (_dir, root, file) = folder();
    let key = vlie_common::ContentHash::of_bytes(root.as_os_str().as_encoded_bytes());
    let locks = vlie_common::user_cache_dir().join("usage-collection");
    std::fs::create_dir_all(&locks).unwrap();
    let permit = std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(locks.join(format!("{key}.lock")))
        .unwrap();
    permit.lock().unwrap();

    let editor = Editor::connect(&[&root]);
    // Wait independently for indexing, while the initial collection cannot
    // finish. Start the release timer only once the file is available.
    let deadline = Instant::now() + PATIENCE;
    loop {
        let indexed = editor
            .endpoint
            .call(root.clone(), &Arc::default(), |state| {
                state.command_snapshot(TextSource::Overlay, None, Isolation::Shared)
            });
        if matches!(indexed, Ok(Ok(snapshot)) if snapshot.vfs.all_files().any(|id| snapshot.db.lookup_file(id).is_some()))
        {
            break;
        }
        assert!(Instant::now() < deadline, "the editor indexes the folder");
        std::thread::sleep(Duration::from_millis(5));
    }

    // Release the collection even if readiness correctly waits for it.
    // If readiness returns early, inspect its snapshot before releasing.
    let (release, wait) = mpsc::channel::<()>();
    let released = std::thread::spawn(move || {
        let _ = wait.recv_timeout(Duration::from_secs(2));
        drop(permit);
    });
    editor.has_applied(&root, &file, "class Saved {}");
    let ready = editor
        .endpoint
        .call(root, &Arc::default(), |state| {
            state.command_snapshot(TextSource::Overlay, None, Isolation::Shared)
        })
        .unwrap()
        .unwrap()
        .db
        .completion_stats()
        .is_some();
    drop(release);
    released.join().unwrap();
    assert!(
        ready,
        "editor readiness returned before usage collection installed its counts"
    );
}

/// REQ-6221: a parse-only staging preview on either retained workspace
/// accepts a syntactically valid edit even if it breaks dependent calls.
#[test]
fn staging_uses_its_selected_verification_on_retained_workspaces() {
    use vlie_common::evaluation::{EvalMode, Verify};

    let (_dir, root, file) = folder();
    let original = "class A { static int value() { return 1; } }";
    std::fs::write(&file, original).unwrap();
    std::fs::write(
        root.join("B.java"),
        "class B { int use() { return A.value(); } }",
    )
    .unwrap();
    std::fs::write(root.join("C.kt"), "fun use() = A.value()\n").unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version":2,"modules":[{"id":":app","path":".","source_roots":[{"path":".","kind":"source","language":"java"}],"dependencies":[]}]}"#,
    )
    .unwrap();
    let script = Script::text(
        "inline",
        "ctx.edits.replace(ctx.find('A#value').items[0].location, 'gone')\nctx.edits",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let call = ScriptCall {
        script: &script,
        arguments: Arguments::Text(&[]),
        ticks: None,
        attached: Attached::Nothing,
        cancelled: &AtomicBool::new(false),
    };
    let mut session = WorkspaceSession::retained();
    let retained = session
        .run_script(&root, &[], call, &mut |_| {}, &mut |_| {})
        .unwrap();
    let editor = Editor::open(&[&root]);
    editor.has_applied(&root, &file, original);
    let attached = run_script_with_editor(
        &editor.endpoint,
        &root,
        TextSource::Overlay,
        call,
        &mut |_| {},
        &mut |_| {},
    )
    .unwrap();
    for output in [retained, attached.output] {
        let report = output.result.unwrap().transaction_report.unwrap();
        assert_eq!(report.status, "dry_run");
        assert!(report.diff.contains("int gone()"), "{report:?}");
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
    editor.has_applied(&root, &file, original);
}

/// REQ-6222: a script reads the workspace of an editor that names the folder
/// by another path than the canonical one, as every editor on Windows does,
/// when the folder has a `.vlie.toml`. Nothing on disk changes, so the first
/// refresh of the workspace settles.
#[test]
fn a_script_reads_an_editor_that_names_its_folder_by_another_path() {
    let (dir, root, _) = folder();
    #[cfg(unix)]
    let (_links, named) = {
        let links = tempfile::tempdir().unwrap();
        let named = links.path().join("link");
        std::os::unix::fs::symlink(dir.path(), &named).unwrap();
        (links, named)
    };
    #[cfg(not(unix))]
    let named = dir.path().to_path_buf();
    assert_ne!(named, root);
    let editor = Editor::connect(&[&named]);
    settle(&editor.endpoint, &root);

    let cancelled = AtomicBool::new(false);
    let script = Script::text(
        "inline",
        "[d.name for d in workspace.file('A.java').declarations()]",
    );
    let call = ScriptCall {
        script: &script,
        arguments: Arguments::Text(&[]),
        ticks: None,
        attached: Attached::Nothing,
        cancelled: &cancelled,
    };
    let mut sources = Vec::new();
    let (ended, end) = mpsc::channel::<()>();
    let output = std::thread::scope(|scope| {
        // A call that never gets its snapshot ends only when it is cancelled.
        let cancelled = &cancelled;
        scope.spawn(move || {
            if end.recv_timeout(PATIENCE) == Err(mpsc::RecvTimeoutError::Timeout) {
                cancelled.store(true, Ordering::Release);
            }
        });
        let output = run_script_with_editor(
            &editor.endpoint,
            &root,
            TextSource::Overlay,
            call,
            &mut |_| {},
            &mut |source| sources.push(source),
        );
        drop(ended);
        output
    });
    assert!(
        !cancelled.load(Ordering::Acquire),
        "the editor's workspace never settled for the script"
    );
    assert_eq!(output.unwrap().output.result.unwrap().text, r#"["Saved"]"#);
    assert_eq!(sources, [RunSource::Editor]);
}

/// REQ-0665: an edit during a run on the editor's own database restarts it
/// on a copy of the new state. A further edit goes ahead while the script
/// reads that copy, and neither ends the run nor shows in its answer.
#[test]
fn a_run_restarts_on_a_copy_that_no_later_edit_cancels() {
    let (_dir, root, file) = folder();
    let mut editor = Editor::open(&[&root]);
    editor.edit(&file, "class First {}");
    editor.has_applied(&root, &file, "class First {}");
    let endpoint = Arc::clone(&editor.endpoint);
    let mut sources = Vec::new();
    let output = run(
        &endpoint,
        &root,
        TextSource::Overlay,
        WAITS,
        &mut |source| {
            sources.push(source);
            match source {
                // The script waits for this edit, whose write waits for the
                // snapshot the script reads.
                RunSource::Editor => editor.edit(&file, "class Renamed {}"),
                RunSource::EditorCopy => {
                    editor.edit(&file, "class Later {}");
                    editor.has_applied(&root, &file, "class Later {}");
                }
                _ => panic!("no session: {source:?}"),
            }
        },
    )
    .unwrap();
    assert_eq!(output.output.result.unwrap().text, r#"["Renamed"]"#);
    assert_eq!(output.unsaved, [file]);
    assert_eq!(sources, [RunSource::Editor, RunSource::EditorCopy]);
}

/// REQ-0788: an editor edit that arrives while a script is inside an overlay
/// check cancels the private check promptly and restarts the script on a copy
/// of the new revision.
#[test]
fn an_overlay_call_restarts_when_an_editor_edit_arrives() {
    let (_dir, root, file) = folder();
    let mut editor = Editor::open(&[&root]);
    editor.edit(&file, "class First {}");
    editor.has_applied(&root, &file, "class First {}");
    let endpoint = Arc::clone(&editor.endpoint);
    let script = "\
def run():
    d = workspace.diagnostics(overlays = [{'path': 'A.java', 'text': 'class Proposed { boolean x = 1; }'}])
    return ([x.code for x in d.items], [x.name for x in workspace.file('A.java').declarations()])
run()";
    let mut sources = Vec::new();
    let output = run(
        &endpoint,
        &root,
        TextSource::Overlay,
        script,
        &mut |source| {
            sources.push(source);
            if source == RunSource::Editor {
                editor.edit(&file, "class Renamed {}");
            }
        },
    )
    .unwrap();
    let value: serde_json::Value =
        serde_json::from_str(&output.output.result.unwrap().text).unwrap();
    assert!(
        value[0]
            .as_array()
            .unwrap()
            .iter()
            .any(|code| code == "J08001"),
        "{value}"
    );
    assert!(
        value[1]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| name == "Renamed"),
        "{value}"
    );
    assert_eq!(sources, [RunSource::Editor, RunSource::EditorCopy]);
}

/// An editor with several folders is refused as it is, whichever
/// text the script asks for: nothing changes its database, so no request of
/// the editor is cancelled.
#[test]
fn an_editor_with_other_folders_is_left_alone() {
    let ((_one, root, file), (_two, other, _)) = (folder(), folder());
    let mut editor = Editor::open(&[&root, &other]);
    editor.edit(&file, "class Unsaved {}");
    editor.has_applied(&root, &file, "class Unsaved {}");
    let revision = editor.revision(&root);
    for source in [TextSource::Overlay, TextSource::Disk] {
        let refused = run(&editor.endpoint, &root, source, "1", &mut |source| {
            panic!("no script runs: {source:?}")
        });
        let error = refused.err().expect("the script sees one folder alone");
        assert!(error.can_fallback(), "{error}");
        assert_eq!(editor.revision(&root), revision);
    }
}

#[test]
fn navigation_disk_snapshot_does_not_retain_a_second_workspace() {
    let (_dir, root, file) = folder();
    let mut editor = Editor::open(&[&root]);
    editor.edit(&file, "class Unsaved884 {}");
    editor.has_applied(&root, &file, "class Unsaved884 {}");
    let mut session = WorkspaceSession::retained();
    session.set_editor(Some(Arc::clone(&editor.endpoint)));
    let override_config = root.join("override.toml");
    std::fs::write(&override_config, "[analysis]\njobs = 1\n").unwrap();
    let request = crate::navigation::Request {
        query: crate::navigation::Query::Navigate {
            operation: vlie::cli::NavigationOperation::Definition,
            target: "A.java::Saved".to_owned(),
        },
        limit: None,
    };
    for config in [None, Some(override_config.as_path())] {
        let answer = session
            .inspect(&root, config, &request, &mut |_| {})
            .unwrap();
        assert_eq!(answer.code, 0);
        assert!(
            matches!(&answer.rows[..], [crate::navigation::Row::Location(found)] if found.target == "Saved")
        );
        assert_eq!(answer.disk_sources, [PathBuf::from("A.java")]);
        assert!(!session.is_loaded());
    }
    editor.has_applied(&root, &file, "class Unsaved884 {}");
}

/// REQ-6222: a query finds the configuration above the link an editor opened
/// its folder through, so it shares the editor's workspace, and the workspace
/// it loads where it can't share has that configuration too.
#[cfg(unix)]
#[test]
fn navigation_reads_the_configuration_above_a_linked_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let file = root.join("A.java");
    std::fs::write(&file, "class Saved {}").unwrap();
    let links = tempfile::tempdir().unwrap();
    let named = links.path().join("link");
    std::os::unix::fs::symlink(&root, &named).unwrap();
    let config = "[lint.groups]\nno-such-group = \"off\"\n";
    std::fs::write(links.path().join(".vlie.toml"), config).unwrap();
    let request = crate::navigation::Request {
        query: crate::navigation::Query::Navigate {
            operation: vlie::cli::NavigationOperation::Definition,
            target: "A.java::Saved".to_owned(),
        },
        limit: None,
    };
    let inspect = |editor: &Editor| {
        let mut session = WorkspaceSession::retained();
        session.set_editor(Some(Arc::clone(&editor.endpoint)));
        let mut warnings = Vec::new();
        let answer = session
            .inspect(&named, None, &request, &mut |warning| {
                warnings.push(warning.to_owned());
            })
            .unwrap();
        assert_eq!(answer.code, 0);
        assert_eq!(answer.rows.len(), 1);
        warnings
            .iter()
            .any(|warning| warning.contains("no-such-group"))
    };

    // The disk snapshot of a shared workspace puts the unsaved text aside.
    let mut editor = Editor::connect(&[&named]);
    editor.edit(&file, "class Unsaved {}");
    editor.has_applied(&root, &file, "class Unsaved {}");
    settle(&editor.endpoint, &root);
    let revision = editor.revision(&root);
    assert!(!inspect(&editor), "no workspace is loaded");
    assert!(
        editor.revision(&root) > revision,
        "the editor's workspace answers"
    );

    // An editor with another folder can't serve the query.
    let other = tempfile::tempdir().unwrap();
    let editor = Editor::connect(&[&named, other.path()]);
    settle(&editor.endpoint, &root);
    assert!(inspect(&editor), "the loaded workspace has the setting");
}

/// REQ-6222: an editor's workspace doesn't serve a check of the same folder
/// through a link that the configuration above both gives other settings.
#[cfg(unix)]
#[test]
fn a_check_through_a_link_with_settings_of_its_own_shares_no_editor() {
    let (_dir, root, _) = folder();
    std::fs::remove_file(root.join(".vlie.toml")).unwrap();
    let links = tempfile::tempdir().unwrap();
    let config = "[lint]\nexclude = [\"first/**\"]\n";
    std::fs::write(links.path().join(".vlie.toml"), config).unwrap();
    let (first, second) = (links.path().join("first"), links.path().join("second"));
    std::os::unix::fs::symlink(&root, &first).unwrap();
    std::os::unix::fs::symlink(&root, &second).unwrap();
    let editor = Editor::connect(&[&first]);
    settle(&editor.endpoint, &root);
    for (project_dir, shares) in [(&first, true), (&second, false)] {
        let mut session = WorkspaceSession::retained();
        session.set_editor(Some(Arc::clone(&editor.endpoint)));
        session
            .check(
                crate::CheckRequest {
                    project_dir,
                    config_path: None,
                    jobs_flag: Some(1),
                    scope: crate::CheckScope::WorkingSet,
                    min_severity: None,
                    reporting: crate::CheckReporting {
                        strict: false,
                        measure: crate::Measure::default(),
                        format: vlie::cli::OutputFormat::Text,
                    },
                },
                |_| {},
            )
            .unwrap();
        assert_eq!(!session.is_loaded(), shares, "{}", project_dir.display());
    }
}

/// REQ-6222: a `check` runs on the workspace of an editor that names the
/// folder by another path, also when `--config` gives the folder's own
/// configuration by a third spelling, and loads nothing beside it.
#[test]
fn a_check_shares_an_editor_that_names_its_folder_by_another_path() {
    let (dir, root, _) = folder();
    #[cfg(unix)]
    let (_links, named) = {
        let links = tempfile::tempdir().unwrap();
        let named = links.path().join("link");
        std::os::unix::fs::symlink(dir.path(), &named).unwrap();
        (links, named)
    };
    #[cfg(not(unix))]
    let named = dir.path().to_path_buf();
    assert_ne!(named, root);
    let editor = Editor::connect(&[&named]);
    settle(&editor.endpoint, &root);
    let mut session = WorkspaceSession::retained();
    session.set_editor(Some(Arc::clone(&editor.endpoint)));
    let mut check = |config: Option<&Path>| {
        let outcome = session.check(
            crate::CheckRequest {
                project_dir: &root,
                config_path: config,
                jobs_flag: Some(1),
                scope: crate::CheckScope::WorkingSet,
                min_severity: None,
                reporting: crate::CheckReporting {
                    strict: false,
                    measure: crate::Measure::default(),
                    format: vlie::cli::OutputFormat::Text,
                },
            },
            |_| {},
        );
        outcome.unwrap();
        session.is_loaded()
    };
    assert!(!check(None), "the editor's workspace serves the check");
    assert!(
        !check(Some(&named.join(".vlie.toml"))),
        "the folder's own configuration is no other one"
    );

    // Another configuration takes a workspace of the command's own.
    let other = tempfile::tempdir().unwrap();
    let config = other.path().join(".vlie.toml");
    std::fs::copy(root.join(".vlie.toml"), &config).unwrap();
    assert!(check(Some(&config)));
}

#[test]
fn attached_editor_check_computes_quick_fixes_for_text_json_and_agent() {
    let (_dir, root, file) = folder();
    std::fs::write(&file, "import java.util.List;\n\nclass A {}\n").unwrap();
    let editor = Editor::open(&[&root]);
    let mut session = WorkspaceSession::retained();
    session.set_editor(Some(Arc::clone(&editor.endpoint)));

    for format in [
        vlie::cli::OutputFormat::Text,
        vlie::cli::OutputFormat::Json,
        vlie::cli::OutputFormat::Agent,
    ] {
        let outcome = session
            .check(
                crate::CheckRequest {
                    project_dir: &root,
                    config_path: None,
                    jobs_flag: Some(1),
                    scope: crate::CheckScope::WorkingSet,
                    min_severity: None,
                    reporting: crate::CheckReporting {
                        strict: false,
                        measure: crate::Measure::default(),
                        format,
                    },
                },
                |_| {},
            )
            .unwrap();
        let finding = outcome
            .diagnostics
            .iter()
            .find(|d| !d.fixes.is_empty())
            .unwrap_or_else(|| {
                panic!("expected attached editor check in {format:?} to compute quick fixes")
            });
        assert!(!finding.fixes.is_empty());
    }
}

/// REQ-0665, REQ-0668: a disk edit after a command-session snapshot is captured
/// must not leak into reads after `tx` staging on another file.
#[test]
fn staged_reads_preserve_captured_snapshot_against_mid_run_disk_edits() {
    use vlie_common::evaluation::{EvalMode, Verify};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    std::fs::write(root.join("B.java"), "class OriginalB {}\n").unwrap();

    let script = Script::text(
        "mid_run_disk",
        "tx.insert('A.java', 0, '// staged\\n')\n[d.name for d in ws.file('B.java').declarations()]",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let call = ScriptCall {
        script: &script,
        arguments: Arguments::Text(&[]),
        ticks: None,
        attached: Attached::Nothing,
        cancelled: &AtomicBool::new(false),
    };
    let mut session = WorkspaceSession::retained();
    let output = session
        .run_script(&root, &[], call, &mut |_| {}, &mut |_| {
            std::fs::write(root.join("B.java"), "class ModifiedOnDisk {}\n").unwrap();
        })
        .unwrap();
    assert_eq!(output.result.unwrap().text, r#"["OriginalB"]"#);
}

/// REQ-0665, REQ-0668: staging an edit to `A.java` in an attached-editor run
/// keeps the editor's unsaved buffer for `B.java` visible in subsequent reads.
#[test]
fn editor_staged_reads_preserve_unsaved_buffers() {
    use vlie_common::evaluation::{EvalMode, Verify};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let file_a = root.join("A.java");
    let file_b = root.join("B.java");
    std::fs::write(&file_a, "class A {}\n").unwrap();
    std::fs::write(&file_b, "class DiskB {}\n").unwrap();

    let mut editor = Editor::open(&[&root]);
    editor.edit(&file_b, "class UnsavedB {}\n");
    editor.has_applied(&root, &file_b, "class UnsavedB {}\n");
    settle(&editor.endpoint, &root);

    let script = Script::text(
        "editor_unsaved",
        "tx.insert('A.java', 0, '// staged\\n')\n[d.name for d in ws.file('B.java').declarations()]",
    )
    .with_evaluation(EvalMode::DryRun, Verify::ParseOk);
    let call = ScriptCall {
        script: &script,
        arguments: Arguments::Text(&[]),
        ticks: None,
        attached: Attached::Nothing,
        cancelled: &AtomicBool::new(false),
    };
    let run = run_script_with_editor(
        &editor.endpoint,
        &root,
        TextSource::Overlay,
        call,
        &mut |_| {},
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(run.output.result.unwrap().text, r#"["UnsavedB"]"#);
    editor.has_applied(&root, &file_b, "class UnsavedB {}\n");
}

/// REQ-6221: `verify = "no_new_errors"` in an attached-editor run evaluates
/// deletes against a private copy rebuilt from the captured editor revision,
/// preserving base `FileId`s and leaving the editor's database untouched.
#[test]
fn editor_no_new_errors_delete_uses_captured_file_ids_without_mutating_editor() {
    use vlie_common::evaluation::{EvalMode, Verify};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let src_p = root.join("src/p");
    std::fs::create_dir_all(&src_p).unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    let model = json!({"version": 2, "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [{"path": "src", "kind": "source", "language": "java"}],
        "dependencies": []
    }]});
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    let file_a = src_p.join("A.java");
    let file_b = src_p.join("B.java");
    std::fs::write(&file_a, "package p;\nclass A { B b; }\n").unwrap();
    std::fs::write(&file_b, "package p;\nclass B {}\n").unwrap();

    let mut editor = Editor::open(&[&root]);
    editor.edit(&file_b, "package p;\nclass B { int x; }\n");
    editor.has_applied(&root, &file_b, "package p;\nclass B { int x; }\n");
    settle(&editor.endpoint, &root);

    let eval_delete = |target: &str| {
        let script = Script::text("del", format!("tx.delete_file('{target}')"))
            .with_evaluation(EvalMode::DryRun, Verify::NoNewErrors);
        let call = ScriptCall {
            script: &script,
            arguments: Arguments::Text(&[]),
            ticks: None,
            attached: Attached::Nothing,
            cancelled: &AtomicBool::new(false),
        };
        run_script_with_editor(
            &editor.endpoint,
            &root,
            TextSource::Overlay,
            call,
            &mut |_| {},
            &mut |_| {},
        )
        .unwrap()
    };

    // Deleting src/p/B.java breaks src/p/A.java and must roll back with J06007.
    let del_b = eval_delete("src/p/B.java");
    let res_b = del_b.output.result.unwrap();
    let report_b = res_b.transaction_report.expect("transaction report");
    assert_eq!(report_b.status, "rolled_back", "{report_b:?}");
    let delta_b = report_b.diagnostics_delta.expect("diagnostics delta");
    assert!(
        delta_b
            .introduced
            .iter()
            .any(|d| d["file"] == "src/p/A.java" && d["code"] == "J06007"),
        "{delta_b:?}"
    );

    // Deleting src/p/A.java introduces no errors and must pass as dry_run.
    let del_a = eval_delete("src/p/A.java");
    let report_a = del_a
        .output
        .result
        .unwrap()
        .transaction_report
        .expect("transaction report");
    assert_eq!(report_a.status, "dry_run");
    let delta_a = report_a.diagnostics_delta.expect("diagnostics delta");
    assert!(delta_a.introduced.is_empty(), "{delta_a:?}");

    // The editor's database still holds both files untouched.
    editor.has_applied(&root, &file_b, "package p;\nclass B { int x; }\n");
    editor.has_applied(&root, &file_a, "package p;\nclass A { B b; }\n");
}
