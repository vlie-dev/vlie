// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The commands the server runs (SPC-0268, ADR-0447): one registry, which
//! `executeCommandProvider` lists exactly, and `workspace/executeCommand`
//! runs, refusing any other name with `InvalidParams` (REQ-9870). A
//! command that edits computes its edit on a snapshot and sends it with
//! `workspace/applyEdit`, telling the user when the client rejects it
//! (REQ-9871).

use std::ops::ControlFlow;

use async_lsp::{ErrorCode, ResponseError};
use futures::future::{BoxFuture, FutureExt};
use gen_lsp_types::{ExecuteCommandOptions, ExecuteCommandRequest, Uri};
use serde_json::Value;

use crate::router::Router;
use crate::server::ServerState;

/// What running a command gives: its result, or the work that gives it
/// once a snapshot has been read or the client has answered.
type Ran = BoxFuture<'static, Result<Value, ResponseError>>;

/// One command: its name and what running it does.
struct Command {
    name: &'static str,
    run: fn(&mut ServerState, &[Value]) -> Ran,
}

/// A command that finishes on the main loop.
fn done(result: Result<Value, ResponseError>) -> Ran {
    std::future::ready(result).boxed()
}

/// Every command the server runs. Adding a command adds one entry here.
static COMMANDS: &[Command] = &[
    Command {
        name: "vlie.sync",
        run: sync,
    },
    Command {
        name: "vlie.restart",
        run: restart,
    },
    Command {
        name: crate::lenses::SHOW_REFERENCES,
        run: show_references,
    },
    Command {
        name: "vlie.openBuildFile",
        run: open_build_file,
    },
    Command {
        name: crate::actions::EXPLAIN_KIND,
        run: explain_action_kind,
    },
    Command {
        name: crate::actions::APPLY_ACTION,
        run: crate::actions::apply,
    },
    Command {
        name: crate::refactor_options::REFACTOR_WITH_OPTIONS,
        run: crate::refactor_options::run,
    },
    Command {
        name: crate::recency::ACCEPTED,
        run: completion_accepted,
    },
];

/// `vlie.completion.accepted [symbol]`: record an accepted completion's
/// symbol in the session's recency list. Only `ServerState` changes; the
/// database takes no write (REQ-1348).
fn completion_accepted(state: &mut ServerState, arguments: &[Value]) -> Ran {
    let Some(symbol) = arguments
        .first()
        .and_then(|symbol| serde_json::from_value(symbol.clone()).ok())
    else {
        return done(Err(ResponseError::new(
            ErrorCode::INVALID_PARAMS,
            "no such symbol",
        )));
    };
    state.recency.accept(symbol);
    done(Ok(Value::Null))
}

/// `vlie.explainActionKind [kind]`: show what the code actions of a kind
/// do, the command each kind's documentation entry names (REQ-9876).
fn explain_action_kind(state: &mut ServerState, arguments: &[Value]) -> Ran {
    let Some(explained) = arguments
        .first()
        .and_then(Value::as_str)
        .and_then(|name| crate::actions::explain(state.fixes, name))
    else {
        return done(Err(ResponseError::new(
            ErrorCode::INVALID_PARAMS,
            "no such code action kind",
        )));
    };
    let _ = state
        .client
        .notify::<gen_lsp_types::ShowMessageNotification>(gen_lsp_types::ShowMessageParams {
            kind: gen_lsp_types::MessageType::Info,
            message: explained.to_owned(),
        });
    done(Ok(Value::Null))
}

/// The `executeCommandProvider` the `initialize` result advertises.
pub fn options() -> ExecuteCommandOptions {
    ExecuteCommandOptions {
        commands: COMMANDS.iter().map(|c| c.name.to_owned()).collect(),
        ..ExecuteCommandOptions::default()
    }
}

/// The workspace folder holding the optional document argument. Only
/// omitting the argument requests every folder.
fn folders_of(
    state: &ServerState,
    arguments: &[Value],
) -> Result<Vec<std::path::PathBuf>, ResponseError> {
    let argument = match arguments {
        [] => return Ok(state.roots.clone()),
        [argument] => argument,
        _ => {
            return Err(ResponseError::new(
                ErrorCode::INVALID_PARAMS,
                "expected at most one document URI",
            ));
        }
    };
    let path = argument
        .as_str()
        .and_then(|uri| crate::uri::to_path(&Uri::from(uri)))
        .ok_or_else(|| {
            ResponseError::new(
                ErrorCode::INVALID_PARAMS,
                "the command's document must be a file URI",
            )
        })?;
    Ok(crate::workspace::folder_holding(&state.roots, &path)
        .into_iter()
        .collect())
}

/// `vlie.sync [document]`: sync the project model of the folder holding
/// the document, or of every folder. Untrusted folders are refused without
/// starting a build process (REQ-0756).
fn sync(state: &mut ServerState, arguments: &[Value]) -> Ran {
    let roots = match folders_of(state, arguments) {
        Ok(roots) => roots,
        Err(error) => return done(Err(error)),
    };
    for root in roots {
        crate::sync::request(state, root);
    }
    done(Ok(Value::Null))
}

/// Loopback event dispatched by `vlie.restart` so database cancellation and
/// replacement happen on the main event loop rather than synchronously inside
/// the `workspace/executeCommand` request handler (`REQ-1305`).
struct RestartRequested;

/// `vlie.restart`: index the workspace again from disk, keeping the open
/// documents.
fn restart(state: &mut ServerState, _: &[Value]) -> Ran {
    let _ = state.client.emit(RestartRequested);
    done(Ok(Value::Null))
}

/// `vlie.showReferences [document, position, locations]`: a lens's
/// command, which the client's references view opens; run on the server it
/// answers with the locations, which is all it carries.
fn show_references(_: &mut ServerState, arguments: &[Value]) -> Ran {
    done(Ok(arguments
        .get(2)
        .cloned()
        .unwrap_or(Value::Array(Vec::new()))))
}

/// `vlie.openBuildFile [document]`: show the build file of the folder
/// holding the document, or of the first folder (REQ-9825). A client that
/// declares `window.showDocument` is asked to open it and the command
/// answers `null`; any other gets the file's location as the command's
/// result, for it to open itself.
fn open_build_file(state: &mut ServerState, arguments: &[Value]) -> Ran {
    let names = [
        "build.gradle.kts",
        "build.gradle",
        "pom.xml",
        "settings.gradle.kts",
        "settings.gradle",
        "MODULE.bazel",
        "WORKSPACE.bazel",
        "WORKSPACE",
        "BUILD.bazel",
        "BUILD",
    ];
    let roots = match folders_of(state, arguments) {
        Ok(roots) => roots,
        Err(error) => return done(Err(error)),
    };
    let found = roots.into_iter().find_map(|root| {
        names.iter().find_map(|name| {
            let path = root.join(name);
            if !path.is_file() {
                return None;
            }
            if *name == "WORKSPACE" {
                let exact = std::fs::read_dir(&root)
                    .ok()
                    .into_iter()
                    .flatten()
                    .flatten()
                    .any(|entry| entry.file_name() == std::ffi::OsStr::new("WORKSPACE"));
                if !exact {
                    return None;
                }
            }
            Some(path)
        })
    });
    let Some(path) = found else {
        return done(Err(ResponseError::new(
            ErrorCode::REQUEST_FAILED,
            "no build file in the workspace folder",
        )));
    };
    let uri = crate::uri::from_path(&path);
    if state.client.filter().negotiated().show_document {
        crate::window::show_document(&state.client, uri);
        return done(Ok(Value::Null));
    }
    let location = gen_lsp_types::Location {
        uri,
        range: gen_lsp_types::Range::default(),
    };
    done(
        serde_json::to_value(location)
            .map_err(|e| ResponseError::new(ErrorCode::INTERNAL_ERROR, e.to_string())),
    )
}

/// Register the command handler.
pub fn register(router: &mut Router<ServerState>) {
    router
        .request::<ExecuteCommandRequest, _>(|state, params| {
            let ran = match COMMANDS.iter().find(|c| c.name == params.command) {
                Some(command) => (command.run)(state, params.arguments.as_deref().unwrap_or(&[])),
                None => done(Err(ResponseError::new(
                    ErrorCode::INVALID_PARAMS,
                    format!("no command {}", params.command),
                ))),
            };
            async move { ran.await.map(Some) }
        })
        .event::<RestartRequested>(|state, _| {
            state.reload();
            ControlFlow::Continue(())
        });
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
    use vlie_common::{FileId, Language};
    use vlie_salsa::{VfsChange, apply_vfs_changes};

    use super::*;

    #[tokio::test]
    async fn malformed_folder_commands_do_not_select_all_folders() {
        let mut state = ServerState::for_test();
        state.roots.push("/workspace".into());
        for arguments in [
            vec![Value::Null],
            vec![json!(true)],
            vec![json!("https://example.invalid/Document.java")],
            vec![json!("file:///workspace/A.java"), json!("extra")],
        ] {
            assert_eq!(
                sync(&mut state, &arguments).await.unwrap_err().code,
                ErrorCode::INVALID_PARAMS
            );
            assert_eq!(
                open_build_file(&mut state, &arguments)
                    .await
                    .unwrap_err()
                    .code,
                ErrorCode::INVALID_PARAMS
            );
        }
        assert_eq!(folders_of(&state, &[]).unwrap(), state.roots);
    }

    /// REQ-1305: `workspace/executeCommand` for `vlie.restart` leaves the
    /// database untouched (neither cancelled nor replaced) and defers the
    /// reload to the `RestartRequested` main-loop event.
    #[tokio::test(flavor = "multi_thread")]
    async fn vlie_restart_leaves_the_database_untouched_until_its_event_runs() {
        let mut state = ServerState::for_test();
        let file = FileId::new(0);
        apply_vfs_changes(
            &mut state.workspace.db,
            &[VfsChange::create(
                file,
                "class A {}\n".into(),
                Language::Java,
                "/w/A.java".into(),
                salsa::Durability::LOW,
            )],
        );
        let snapshot = state.snapshot();
        let internal_before = state.workspace.internal_changes;

        let response = restart(&mut state, &[]).await.unwrap();
        assert_eq!(response, Value::Null);
        assert_eq!(state.workspace.internal_changes, internal_before);
        assert!(
            state.workspace.db.lookup_file(file).is_some(),
            "the request handler must not replace the database"
        );
        assert!(
            !crate::cancellation::revision_cancelled(&snapshot),
            "the request handler must not cancel snapshots on the database"
        );
        drop(snapshot);

        // Drive the production `commands::register` router inside `MainLoop`
        // and verify the emitted `RestartRequested` event performs the reload.
        struct RunRestart(tokio::sync::oneshot::Sender<(u64, bool, bool)>);
        struct Inspect(tokio::sync::oneshot::Sender<(u64, bool, bool)>);

        let (snapshot_tx, snapshot_rx) = tokio::sync::oneshot::channel();
        let snapshot_tx = parking_lot::Mutex::new(Some(snapshot_tx));
        let (client_io, server_io) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server_io);
        let (main_loop, socket) = async_lsp::MainLoop::new_server(|socket| {
            let filter = Arc::new(crate::capabilities::CapabilityFilter::new());
            let client = crate::bridge::Client::new(socket, filter.clone());
            let mut state = ServerState::new(client);
            apply_vfs_changes(
                &mut state.workspace.db,
                &[VfsChange::create(
                    file,
                    "class A {}\n".into(),
                    Language::Java,
                    "/w/A.java".into(),
                    salsa::Durability::LOW,
                )],
            );
            let snap = state.snapshot();
            if let Some(tx) = snapshot_tx.lock().take() {
                let _ = tx.send(snap);
            }
            let mut router = Router::new(state, filter);
            register(&mut router);
            router
                .event::<RunRestart>(|state, RunRestart(done_tx)| {
                    drop(restart(state, &[]));
                    // Queue `Inspect` behind the `RestartRequested` event just
                    // emitted by `restart`.
                    let _ = state.client.emit(Inspect(done_tx));
                    ControlFlow::Continue(())
                })
                .event::<Inspect>(move |state, Inspect(done_tx)| {
                    let _ = done_tx.send((
                        state.workspace.internal_changes,
                        state.workspace.db.lookup_file(file).is_some(),
                        state.workspace.rebuilds.is_building(),
                    ));
                    ControlFlow::Continue(())
                });
            router
        });
        let loop_task = tokio::spawn(async move {
            let _ = main_loop
                .run(
                    futures::io::BufReader::new(server_read.compat()),
                    server_write.compat_write(),
                )
                .await;
        });

        let loop_snapshot = snapshot_rx.await.unwrap();
        // Hold the snapshot on a worker thread that drops it as soon as the
        // `RestartRequested` event triggers cancellation, mirroring an
        // in-flight analysis thread.
        let watcher = tokio::task::spawn_blocking(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while std::time::Instant::now() < deadline {
                if crate::cancellation::revision_cancelled(&loop_snapshot) {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            false
        });

        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
        socket.emit(RunRestart(done_tx)).unwrap();
        let (internal_after, file_present, building) =
            tokio::time::timeout(std::time::Duration::from_secs(10), done_rx)
                .await
                .expect("the RestartRequested event never ran")
                .unwrap();
        assert!(
            watcher.await.unwrap(),
            "the main-loop event cancels the old database"
        );
        assert!(internal_after > 0);
        assert!(!file_present, "the main-loop event replaces the database");
        assert!(building, "the main-loop event marks indexing as building");
        assert!(
            serde_json::to_value(options()).unwrap()["commands"]
                .as_array()
                .unwrap()
                .contains(&json!("vlie.restart"))
        );
        drop(client_io);
        let _ = loop_task.await;
    }

    #[tokio::test]
    async fn open_build_file_finds_bazel_workspace_descriptor_and_ignores_workspace_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir(root.join("workspace")).unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![root.to_path_buf()];

        assert!(open_build_file(&mut state, &[]).await.is_err());

        std::fs::write(root.join("MODULE.bazel"), "").unwrap();
        let loc = open_build_file(&mut state, &[])
            .await
            .expect("MODULE.bazel should open");
        assert!(
            loc["uri"]
                .as_str()
                .is_some_and(|u| u.ends_with("/MODULE.bazel")),
            "{loc}"
        );
    }
}
