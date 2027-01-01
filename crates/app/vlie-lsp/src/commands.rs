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
pub type Ran = BoxFuture<'static, Result<Value, ResponseError>>;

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
pub fn folders_of(
    state: &ServerState,
    arguments: &[Value],
) -> Result<Vec<std::path::PathBuf>, ResponseError> {
    let Some(path) = command_document(arguments)? else {
        return Ok(state.roots.clone());
    };
    Ok(vlie_sync_dispatch::folder_holding(&state.roots, &path)
        .into_iter()
        .collect())
}

/// Validate the optional document argument without inspecting the disk.
fn command_document(arguments: &[Value]) -> Result<Option<std::path::PathBuf>, ResponseError> {
    let argument = match arguments {
        [] => return Ok(None),
        [argument] => argument,
        _ => {
            return Err(ResponseError::new(
                ErrorCode::INVALID_PARAMS,
                "expected at most one document URI",
            ));
        }
    };
    argument
        .as_str()
        .and_then(|uri| crate::uri::to_path(&Uri::from(uri)))
        .map(Some)
        .ok_or_else(|| {
            ResponseError::new(
                ErrorCode::INVALID_PARAMS,
                "the command's document must be a file URI",
            )
        })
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
/// holding the document, or the first folder with a build file (REQ-9825).
/// A client that declares `window.showDocument` is asked to open it and
/// the command answers `null`; any other gets the file's location as the
/// command's result, for it to open itself.
fn open_build_file(state: &mut ServerState, arguments: &[Value]) -> Ran {
    let document = match command_document(arguments) {
        Ok(document) => document,
        Err(error) => return done(Err(error)),
    };
    let roots = state.roots.clone();
    crate::executor::on_disk(
        state,
        &state.roots,
        move || vlie_sync_dispatch::build_file_for(&roots, document.as_deref()),
        |state, found| {
            let Some(path) = found else {
                return Err(ResponseError::new(
                    ErrorCode::REQUEST_FAILED,
                    "no build file in the workspace folder",
                ));
            };
            let uri = crate::uri::from_path(&path);
            if state.client.filter().negotiated().show_document {
                vlie_lsp_delivery::window::show_document(&state.client, uri);
                return Ok(Value::Null);
            }
            let location = gen_lsp_types::Location {
                uri,
                range: gen_lsp_types::Range::default(),
            };
            serde_json::to_value(location)
                .map_err(|e| ResponseError::new(ErrorCode::INTERNAL_ERROR, e.to_string()))
        },
    )
    .boxed()
}

/// Execute a command on the current session and capture its asynchronous
/// result. The request handler uses this same dispatch table.
pub fn execute(state: &mut ServerState, name: &str, arguments: &[Value]) -> Ran {
    match COMMANDS.iter().find(|command| command.name == name) {
        Some(command) => (command.run)(state, arguments),
        None => done(Err(ResponseError::new(
            ErrorCode::INVALID_PARAMS,
            format!("no command {name}"),
        ))),
    }
}

/// Register the command handler.
pub fn register(router: &mut Router<ServerState>) {
    router
        .request::<ExecuteCommandRequest, _>(|state, params| {
            let ran = execute(
                state,
                &params.command,
                params.arguments.as_deref().unwrap_or(&[]),
            );
            async move { ran.await.map(Some) }
        })
        .event::<RestartRequested>(|state, _| {
            state.reload();
            ControlFlow::Continue(())
        });
}
