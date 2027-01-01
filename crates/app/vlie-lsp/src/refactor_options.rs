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

use crate::actions::{ActionEdit, current_action, require_apply_edit, resolve_edit, send_edit};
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

/// Action edit computation scheduled after the editor answers.
pub type Computed = BoxFuture<'static, Result<ActionEdit, ResponseError>>;

/// The answers are in: compute the edit on the main loop, where the
/// document may have changed while the user answered.
pub struct AnswersReady {
    /// Action and collected answers.
    pub data: ResolveData,
    /// Options whose defaults still need replacement in the editor.
    pub defaulted: Vec<SmolStr>,
    /// Receives the scheduled edit computation from the writer.
    pub computed: oneshot::Sender<Option<Computed>>,
}

fn refused(
    code: ErrorCode,
    message: &'static str,
) -> BoxFuture<'static, Result<Value, ResponseError>> {
    std::future::ready(Err(ResponseError::new(code, message))).boxed()
}

/// The options of the action `data` names, on the current text. `None`
/// before semantic analysis is ready.
pub fn declared(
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
            let options = current_action(fixes, db, file, &data, || shown.report(db), &|| {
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
