// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A refactoring that declares options (SPC-0370): the command its code
//! action runs asks the user for each answer, then computes the edit and
//! sends it.
//!
//! A choice is asked with `window/showMessageRequest`, any other value with
//! [`InputRequest`], which a client that declares
//! `experimental.vlieInputRequest` answers. Any other client gets each such
//! option's default, left for the user to replace where it takes snippet
//! edits, and no refactoring for an option without one.

use async_lsp::{ErrorCode, ResponseError};
use futures::future::{BoxFuture, FutureExt};
use gen_lsp_types::{
    ExecuteCommandRequest, LspRequestMethod, MessageActionItem, MessageDirection, MessageType,
    Request, ShowMessageNotification, ShowMessageParams, ShowMessageRequest,
    ShowMessageRequestParams,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use smol_str::SmolStr;
use tokio::sync::oneshot;
use vlie_ide_edit::code_action_api::{Answers, OptionKind, RefactoringOption};

use crate::actions::{ActionEdit, current_fix, require_apply_edit, resolve_edit, send_edit};
use crate::bridge::Client;
use crate::executor::{available, on_document};
use crate::formatting::FormatRequest;
use crate::resolve::{ResolveData, ResolveItem};
use crate::router::Router;
use crate::server::ServerState;

/// The command a code action with options carries; its one argument is the
/// action's [`ResolveData`].
pub const REFACTOR_WITH_OPTIONS: &str = "vlie.refactorWithOptions";

/// `vlie/inputRequest`: ask the user for one value. The result is the text
/// the user entered, or `null` when the user cancels.
#[derive(Copy, Clone, Debug)]
pub struct InputRequest;

impl Request for InputRequest {
    type Params = InputParams;
    type Result = Option<String>;
    const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("vlie/inputRequest");
    const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ServerToClient;
}

/// The parameters of `vlie/inputRequest`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InputParams {
    /// The title of the action the value is for.
    pub title: String,
    /// The option's key.
    pub key: String,
    /// What to ask the user.
    pub label: String,
    /// What the value is.
    pub kind: InputKind,
    /// The value to start the input with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

/// What an input's value is, which a client may use to complete it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InputKind {
    /// Free text.
    Text,
    /// A type as the file would write it.
    TypeName,
    /// A package name.
    PackageName,
    /// A class name.
    ClassName,
}

/// What the user answered.
struct Answered {
    answers: Answers,
    /// The options answered by their default, which the edit leaves for the
    /// user to replace.
    defaulted: Vec<SmolStr>,
}

/// Why no edit follows.
enum Stopped {
    /// The user dismissed a question.
    Cancelled,
    /// The client can't ask for an option that has no default.
    Unaskable(String),
    /// The client didn't answer.
    Failed(ResponseError),
}

type Computed = BoxFuture<'static, Result<ActionEdit, ResponseError>>;

/// The answers are in: compute the edit on the main loop, where the
/// document may have changed while the user answered.
struct AnswersReady {
    data: ResolveData,
    defaulted: Vec<SmolStr>,
    computed: oneshot::Sender<Option<Computed>>,
}

fn refused(
    code: ErrorCode,
    message: &'static str,
) -> BoxFuture<'static, Result<Value, ResponseError>> {
    std::future::ready(Err(ResponseError::new(code, message))).boxed()
}

/// The options of the action `data` names, on the current text. `None`
/// before semantic analysis is ready.
fn declared(
    state: &mut ServerState,
    data: ResolveData,
) -> Option<
    impl Future<Output = Result<Vec<RefactoringOption>, ResponseError>> + Send + 'static + use<>,
> {
    if !available::<ExecuteCommandRequest>(state) {
        return None;
    }
    let uri = data.document();
    let shown = crate::server::shown_of(state, &uri);
    let format = FormatRequest::new(state, &uri, None);
    let fixes = state.fixes;
    let computed =
        on_document::<ExecuteCommandRequest, _, _>(state, &uri, None, move |db, document, _| {
            let file = document.workspace()?;
            let options = current_fix(fixes, db, file, &data, || shown.report(db), &|| {
                format.options().imports
            })
            .map(|fix| fixes.options(db, file, &fix))
            .filter(|options| !options.is_empty());
            Some(options.ok_or_else(|| {
                ResponseError::new(
                    ErrorCode::CONTENT_MODIFIED,
                    "the document no longer offers this action",
                )
            }))
        });
    Some(async move {
        computed.await?.ok_or_else(|| {
            ResponseError::new(ErrorCode::INVALID_PARAMS, "the action's document is gone")
        })?
    })
}

fn failed(error: &async_lsp::Error) -> Stopped {
    Stopped::Failed(ResponseError::new(
        ErrorCode::REQUEST_FAILED,
        format!("the editor didn't answer the question: {error}"),
    ))
}

/// Ask for each of `options`, in order.
async fn ask(
    client: &Client,
    title: &str,
    options: &[RefactoringOption],
    takes_input: bool,
) -> Result<Answered, Stopped> {
    // Refuse before asking anything the user would answer in vain.
    if !takes_input
        && let Some(option) = options.iter().find(|option| {
            !matches!(option.kind, OptionKind::Choice(_)) && option.default.is_none()
        })
    {
        return Err(Stopped::Unaskable(format!(
            "{title} needs a value for '{}', which this editor can't ask for",
            option.label
        )));
    }
    let mut answered = Answered {
        answers: Answers::new(),
        defaulted: Vec::new(),
    };
    for option in options {
        let kind = match &option.kind {
            OptionKind::Choice(choices) => {
                let value = choose(client, title, option, choices).await?;
                answered.answers.insert(option.key.clone(), value);
                continue;
            }
            OptionKind::Text => InputKind::Text,
            OptionKind::TypeName => InputKind::TypeName,
            OptionKind::PackageName => InputKind::PackageName,
            OptionKind::ClassName => InputKind::ClassName,
        };
        let value = if takes_input {
            client
                .request::<InputRequest>(InputParams {
                    title: title.to_owned(),
                    key: option.key.to_string(),
                    label: option.label.clone(),
                    kind,
                    default: option.default.as_ref().map(SmolStr::to_string),
                })
                .await
                .map_err(|error| failed(&error))?
                .map(SmolStr::from)
                .ok_or(Stopped::Cancelled)?
        } else {
            answered.defaulted.push(option.key.clone());
            option.default.clone().ok_or(Stopped::Cancelled)?
        };
        answered.answers.insert(option.key.clone(), value);
    }
    Ok(answered)
}

/// Ask for one of `choices`, the default first.
async fn choose(
    client: &Client,
    title: &str,
    option: &RefactoringOption,
    choices: &[SmolStr],
) -> Result<SmolStr, Stopped> {
    let default = option.default.as_ref();
    let actions = default
        .into_iter()
        .filter(|default| choices.contains(default))
        .chain(choices.iter().filter(|choice| Some(*choice) != default))
        .map(|choice| MessageActionItem {
            title: choice.to_string(),
            properties: Default::default(),
        })
        .collect();
    client
        .request::<ShowMessageRequest>(ShowMessageRequestParams {
            kind: MessageType::Info,
            message: format!("{title}: {}", option.label),
            actions: Some(actions),
        })
        .await
        .map_err(|error| failed(&error))?
        .map(|action| SmolStr::from(action.title))
        .ok_or(Stopped::Cancelled)
}

/// `vlie.refactorWithOptions [data]`: ask for the options of the action
/// `data` names, compute its edit and send it with `workspace/applyEdit`.
pub fn run(
    state: &mut ServerState,
    arguments: &[Value],
) -> BoxFuture<'static, Result<Value, ResponseError>> {
    let data = ResolveData::from_value(arguments.first());
    let Some((mut data, title)) = data.and_then(|data| match &data.item {
        ResolveItem::Action { title, .. } => {
            let title = title.clone();
            Some((data, title))
        }
        _ => None,
    }) else {
        return refused(
            ErrorCode::INVALID_PARAMS,
            "the argument names no code action",
        );
    };
    if available::<ExecuteCommandRequest>(state)
        && let Err(error) = require_apply_edit(state)
    {
        return std::future::ready(Err(error)).boxed();
    }
    let Some(options) = declared(state, data.clone()) else {
        return std::future::ready(Ok(Value::Null)).boxed();
    };
    let negotiated = state.client.filter().negotiated();
    let takes_input = negotiated.input_request;
    let marks_refactorings = negotiated.edit_metadata;
    let client = state.client.clone();
    async move {
        let options = options.await?;
        let answered = match ask(&client, &title, &options, takes_input).await {
            Ok(answered) => answered,
            Err(Stopped::Cancelled) => return Ok(Value::Null),
            Err(Stopped::Unaskable(message)) => {
                let _ = client.notify::<ShowMessageNotification>(ShowMessageParams {
                    kind: MessageType::Error,
                    message,
                });
                return Ok(Value::Null);
            }
            Err(Stopped::Failed(error)) => return Err(error),
        };
        if let ResolveItem::Action { code_action, .. } = &mut data.item {
            code_action.set_answers(answered.answers);
        }
        let (computed, ready) = oneshot::channel();
        client
            .emit(AnswersReady {
                data,
                defaulted: answered.defaulted,
                computed,
            })
            .map_err(failed_to_compute)?;
        let Some(computed) = ready.await.map_err(failed_to_compute)? else {
            return Ok(Value::Null);
        };
        send_edit(&client, title, computed.await?, marks_refactorings).await
    }
    .boxed()
}

fn failed_to_compute(error: impl std::fmt::Display) -> ResponseError {
    ResponseError::new(
        ErrorCode::INTERNAL_ERROR,
        format!("the session ended before the edit was computed: {error}"),
    )
}

/// Register the handler that computes an answered refactoring's edit.
pub fn register(router: &mut Router<ServerState>) {
    router.event::<AnswersReady>(|state, ready| {
        let computed = resolve_edit::<ExecuteCommandRequest>(state, ready.data, ready.defaulted)
            .map(FutureExt::boxed);
        // The command's request may have been cancelled meanwhile.
        let _ = ready.computed.send(computed);
        std::ops::ControlFlow::Continue(())
    });
}

#[cfg(test)]
mod tests {
    use std::ops::ControlFlow;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use gen_lsp_types::{DidOpenTextDocumentParams, LanguageKind, TextDocumentItem};
    use parking_lot::Mutex;
    use rowan::TextRange;
    use salsa::{Database, Durability};
    use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};
    use vlie_core::{ContentHash, Language};
    use vlie_ide_edit::formatting::FormatOptions;
    use vlie_ide_edit::transaction::{RefactoringTransaction, TransactionError};
    use vlie_salsa::{AvailabilityLevel, SourceFile, VlieDatabase};
    use {
        vlie_ide_edit::code_action_api::{CodeActionKind, CodeActionData, CodeActionProvider},
        vlie_ide_code_actions::code_actions::CodeActionRegistry,
    };

    use super::*;

    struct PauseOnce;

    static PAUSE_ONCE: &[&dyn CodeActionProvider] = &[&PauseOnce];
    static OPTION_RUNS: AtomicUsize = AtomicUsize::new(0);
    static COMPUTE_RUNS: AtomicUsize = AtomicUsize::new(0);
    static OPTION_ENTERED: Mutex<Option<oneshot::Sender<()>>> = Mutex::new(None);
    static COMPUTE_ENTERED: Mutex<Option<oneshot::Sender<()>>> = Mutex::new(None);

    fn pause_until_cancelled(db: &VlieDatabase, entered: &Mutex<Option<oneshot::Sender<()>>>) {
        if let Some(tx) = entered.lock().take() {
            let _ = tx.send(());
        }
        loop {
            db.unwind_if_revision_cancelled();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    impl CodeActionProvider for PauseOnce {
        fn kind(&self) -> CodeActionKind {
            CodeActionKind::Rewrite
        }

        fn languages(&self) -> &'static [Language] {
            &[Language::Java]
        }

        fn id(&self, _: &CodeActionData) -> SmolStr {
            "pause_once".into()
        }

        fn offer_range(
            &self,
            db: &VlieDatabase,
            file: SourceFile,
            _: TextRange,
        ) -> Vec<(String, CodeActionData)> {
            let Some(start) = file.content(db).find("class Old") else {
                return Vec::new();
            };
            vec![(
                "Change header".to_owned(),
                CodeActionData::Refactoring {
                    action: "pause_once".into(),
                    kind: CodeActionKind::Rewrite,
                    start: start as u32,
                    end: (start + "class Old".len()) as u32,
                    options: Answers::new(),
                },
            )]
        }

        fn options(
            &self,
            db: &VlieDatabase,
            _: SourceFile,
            data: &CodeActionData,
        ) -> Vec<RefactoringOption> {
            let CodeActionData::Refactoring { .. } = data else {
                return Vec::new();
            };
            if OPTION_RUNS.fetch_add(1, Ordering::SeqCst) == 0 {
                pause_until_cancelled(db, &OPTION_ENTERED);
            }
            vec![RefactoringOption {
                key: "name".into(),
                label: "New name".to_owned(),
                kind: OptionKind::Text,
                default: Some("Renamed".into()),
            }]
        }

        fn compute(
            &self,
            _: &[&dyn CodeActionProvider],
            db: &VlieDatabase,
            file: SourceFile,
            data: &CodeActionData,
            _: &FormatOptions,
        ) -> Option<Result<RefactoringTransaction, TransactionError>> {
            let CodeActionData::Refactoring {
                start,
                end,
                options,
                ..
            } = data
            else {
                return None;
            };
            if COMPUTE_RUNS.fetch_add(1, Ordering::SeqCst) == 0 {
                pause_until_cancelled(db, &COMPUTE_ENTERED);
            }
            let name = options.get("name")?;
            let range = TextRange::new((*start).into(), (*end).into());
            let mut transaction = RefactoringTransaction::new("Change header");
            Some(
                transaction
                    .edit(db, file.file_id(db), range, format!("class {name}"))
                    .and_then(|()| transaction.validate(db)),
            )
        }
    }

    /// An internal change (such as background usage collection finishing)
    /// that cancels the snapshot during option lookup or post-answer edit
    /// computation must rerun cleanly instead of failing with
    /// `ContentModified` and discarding the user's answers.
    #[tokio::test(flavor = "multi_thread")]
    async fn internal_change_reruns_option_lookup_and_edit_computation() {
        struct Setup {
            path: PathBuf,
            text: String,
            done: oneshot::Sender<()>,
        }
        struct StartDeclared {
            data: ResolveData,
            answer: oneshot::Sender<Result<Vec<RefactoringOption>, ResponseError>>,
        }
        struct InternalChange;

        OPTION_RUNS.store(0, Ordering::SeqCst);
        COMPUTE_RUNS.store(0, Ordering::SeqCst);
        let (opt_tx, opt_rx) = oneshot::channel();
        let (cmp_tx, cmp_rx) = oneshot::channel();
        *OPTION_ENTERED.lock() = Some(opt_tx);
        *COMPUTE_ENTERED.lock() = Some(cmp_tx);

        let (client_io, server_io) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server_io);
        let (session, client) = crate::transport::Session::new(|client| {
            let filter = client.filter().clone();
            let mut router = Router::new(ServerState::new(client), filter);
            crate::executor::register(&mut router);
            register(&mut router);
            router
                .event::<Setup>(|state, Setup { path, text, done }| {
                    state.set_code_action_registry(CodeActionRegistry::new(PAUSE_ONCE));
                    state
                        .workspace
                        .db
                        .set_availability(AvailabilityLevel::FullSemantic);
                    state.did_open(DidOpenTextDocumentParams {
                        text_document: TextDocumentItem {
                            uri: crate::uri::from_path(&path),
                            language_id: LanguageKind::Java,
                            version: 1,
                            text,
                        },
                    });
                    let _ = done.send(());
                    ControlFlow::Continue(())
                })
                .event::<StartDeclared>(|state, StartDeclared { data, answer }| {
                    let fut = declared(state, data).expect("command available");
                    tokio::spawn(async move {
                        let _ = answer.send(fut.await);
                    });
                    ControlFlow::Continue(())
                })
                .event::<InternalChange>(|state, InternalChange| {
                    state.internal_change();
                    state.workspace.db.synthetic_write(Durability::LOW);
                    ControlFlow::Continue(())
                });
            router
        });
        let loop_task = tokio::spawn(async move {
            let _ = session
                .run(
                    futures::io::BufReader::new(server_read.compat()),
                    server_write.compat_write(),
                )
                .await;
        });

        let workspace = tempfile::tempdir().unwrap();
        let path = workspace.path().join("A.java");
        let text = "class Old {}\n".to_owned();
        let uri = crate::uri::from_path(&path);
        let (setup_tx, setup_rx) = oneshot::channel();
        client
            .emit(Setup {
                path,
                text: text.clone(),
                done: setup_tx,
            })
            .unwrap();
        setup_rx.await.unwrap();

        let data = ResolveData::new(
            &uri,
            &ContentHash::of(&text),
            ResolveItem::Action {
                title: "Change header".to_owned(),
                code_action: CodeActionData::Refactoring {
                    action: "pause_once".into(),
                    kind: CodeActionKind::Rewrite,
                    start: 0,
                    end: "class Old".len() as u32,
                    options: Answers::new(),
                },
                anchor: None,
            },
        );

        let patience = Duration::from_secs(10);

        // 1. Internal change during option lookup (`declared`) reruns cleanly.
        let (decl_tx, decl_rx) = oneshot::channel();
        client
            .emit(StartDeclared {
                data: data.clone(),
                answer: decl_tx,
            })
            .unwrap();
        tokio::time::timeout(patience, opt_rx)
            .await
            .expect("options lookup entered")
            .unwrap();
        client.emit(InternalChange).unwrap();
        let options = tokio::time::timeout(patience, decl_rx)
            .await
            .expect("options lookup finished")
            .unwrap()
            .expect("options lookup reran after internal change");
        assert_eq!(options.len(), 1);
        assert_eq!(OPTION_RUNS.load(Ordering::SeqCst), 2);

        // 2. Internal change during post-answer edit computation (`AnswersReady`) reruns cleanly.
        let mut answered = data;
        if let ResolveItem::Action { code_action, .. } = &mut answered.item {
            let mut answers = Answers::new();
            answers.insert("name".into(), "Fresh".into());
            code_action.set_answers(answers);
        }
        let (computed_tx, computed_rx) = oneshot::channel();
        client
            .emit(AnswersReady {
                data: answered,
                defaulted: Vec::new(),
                computed: computed_tx,
            })
            .unwrap();
        let computed = tokio::time::timeout(patience, computed_rx)
            .await
            .expect("answers ready handled")
            .unwrap()
            .expect("edit computation started");
        let edit_task = tokio::spawn(computed);
        tokio::time::timeout(patience, cmp_rx)
            .await
            .expect("edit computation entered")
            .unwrap();
        client.emit(InternalChange).unwrap();
        let _edit = tokio::time::timeout(patience, edit_task)
            .await
            .expect("edit computation finished")
            .unwrap()
            .expect("edit computation reran after internal change");
        assert_eq!(COMPUTE_RUNS.load(Ordering::SeqCst), 2);

        drop(client_io);
        drop(client);
        let _ = loop_task.await;
    }
}
