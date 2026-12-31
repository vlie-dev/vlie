// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code actions, adapted from `vlie_service::fixes` (SPC-0370).
//!
//! `textDocument/codeAction` lists the fixes the diagnostics the client was
//! sent in the range offer, through the `vlie_service::fixes` registry and
//! with each diagnostic as it was sent, then source actions and range
//! refactorings. On a changed document, quick fixes follow the matching
//! diagnostic and refactorings follow the declaration. If the target
//! is gone, resolve fails with `ContentModified`. A client that can't
//! resolve an action's edit but accepts `workspace/applyEdit` gets each
//! action with the [`APPLY_ACTION`] command, which computes the edit when
//! the user runs it and sends it (REQ-9941); one that accepts neither gets
//! the edit with the list (REQ-1463). A request the editor sends on its own
//! with no `only` gets no source action (REQ-9940).

use async_lsp::{ErrorCode, ResponseError};
use futures::future::{BoxFuture, FutureExt};
use gen_lsp_types::{
    ApplyWorkspaceEditParams, ApplyWorkspaceEditRequest, CodeAction, CodeActionRequest,
    CodeActionResolveRequest, CodeActionResponse, CodeActionTriggerKind,
    Diagnostic as LspDiagnostic, ExecuteCommandRequest, MessageType, Request,
    ShowMessageNotification, ShowMessageParams, WorkspaceEdit, WorkspaceEditMetadata,
};
use rowan::TextRange;
use rustc_hash::FxHashMap;
use serde_json::{Value, json};
use smol_str::SmolStr;
use vlie_common::Diagnostic;
use vlie_salsa::{SourceFile, VlieDatabase};
use vlie_service::fixes::{
    ActionAnchor, ActionKind, CodeAction as OfferedAction, FixData, FixRegistry, Listing,
};
use vlie_service::formatting::{FormatOptions, ImportLayout};

use crate::bridge::Client;
use crate::diagnostics::{FileReport, Shown};
use crate::edits::EditContext;
use crate::executor::{available, on_document};
use crate::formatting::FormatRequest;
use crate::refactor_options::REFACTOR_WITH_OPTIONS;
use crate::resolve::{ResolveData, ResolveItem};
use crate::router::Router;
use crate::server::ServerState;

/// The command that explains a code action kind (REQ-9876).
pub const EXPLAIN_KIND: &str = "vlie.explainActionKind";

/// What the actions of `kind` do, as the explanation command shows it.
fn explanation(kind: ActionKind) -> &'static str {
    match kind {
        ActionKind::QuickFix => {
            "A quick fix resolves the diagnostic it's offered for, such as importing an \
             unresolved type or removing an unused import."
        }
        ActionKind::OrganizeImports => {
            "Organize imports removes the unused and the duplicate imports and orders the \
             rest, Java's static imports after the others, and changes nothing else."
        }
        ActionKind::FixAll => {
            "Fix all applies, as one edit, every fix whose diagnostic offers only one, and \
             leaves a fix that needs a choice, such as one of two imports, to its quick fix."
        }
        ActionKind::Extract => {
            "An extract refactoring moves the selected code into a new declaration, such as \
             an interface, and makes the code use it."
        }
        ActionKind::Inline => {
            "An inline refactoring replaces each use of a declaration with what it names."
        }
        ActionKind::Rewrite => {
            "A rewrite changes code in place, such as adding a missing @Override to a Java method."
        }
        ActionKind::Move => {
            "A move refactoring moves a declaration elsewhere, such as a type to its own \
             file, and updates what refers to it."
        }
    }
}

/// The explanation of the kind named `name`, or `None` for a kind the
/// server doesn't offer.
pub fn explain(fixes: FixRegistry, name: &str) -> Option<&'static str> {
    fixes
        .offered_kinds()
        .into_iter()
        .find(|kind| kind.as_str() == name)
        .map(explanation)
}

/// The `codeActionProvider` options: the kinds, resolve, and a
/// documentation entry per kind whose command explains it (REQ-9876).
pub fn options(fixes: FixRegistry) -> Value {
    let offered = fixes.offered_kinds();
    let kinds: Vec<&str> = offered.iter().copied().map(ActionKind::as_str).collect();
    let documentation: Vec<Value> = offered
        .into_iter()
        .map(|kind| {
            json!({
                "kind": kind.as_str(),
                "command": {
                    "title": format!("What {} does", kind.as_str()),
                    "command": EXPLAIN_KIND,
                    "arguments": [kind.as_str()],
                },
            })
        })
        .collect();
    json!({"codeActionKinds": kinds, "resolveProvider": true, "documentation": documentation})
}

/// Whether `kind` is among `only`, the kinds a request asks for: a kind
/// asks for itself and every kind below it, `source` for
/// `source.organizeImports`, and an absent list for every kind.
fn wanted(only: Option<&[String]>, kind: ActionKind) -> bool {
    let name = kind.as_str();
    only.is_none_or(|kinds| {
        kinds.iter().any(|k| {
            k.is_empty()
                || name == k
                || name
                    .strip_prefix(k.as_str())
                    .is_some_and(|rest| rest.starts_with('.'))
        })
    })
}

/// How an action reaches its edit, by what the client supports.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Delivery {
    /// The client resolves the edit with `codeAction/resolve`.
    Resolve,
    /// The action runs [`APPLY_ACTION`], which sends the edit.
    Command,
    /// The edit comes with the list.
    Eager,
}

impl Delivery {
    fn of(state: &ServerState) -> Option<Self> {
        let negotiated = state.client.filter().negotiated();
        if negotiated.code_action_literals
            && negotiated.code_action_data
            && negotiated.code_action_resolve_edit
        {
            Some(Delivery::Resolve)
        } else if negotiated.apply_edit {
            Some(Delivery::Command)
        } else if negotiated.code_action_literals {
            Some(Delivery::Eager)
        } else {
            None
        }
    }
}

/// The metadata of an edit `workspace/applyEdit` sends: a refactoring's
/// is marked as one for a client that reads edit metadata (REQ-9872).
fn edit_metadata(refactoring: bool, supported: bool) -> Option<WorkspaceEditMetadata> {
    (refactoring && supported).then_some(WorkspaceEditMetadata {
        is_refactoring: Some(true),
    })
}

/// The command a code action carries for a client that can't resolve its
/// edit; its one argument is the action's [`ResolveData`].
pub const APPLY_ACTION: &str = "vlie.applyCodeAction";

/// `vlie.applyCodeAction [data]`: compute the edit of the action `data`
/// names on the current text, send it with `workspace/applyEdit`, and tell
/// the user when the client rejects it (REQ-9871, REQ-9941).
pub fn apply(
    state: &mut ServerState,
    arguments: &[Value],
) -> BoxFuture<'static, Result<Value, ResponseError>> {
    let Some(data) = ResolveData::from_value(arguments.first()) else {
        return std::future::ready(Err(ResponseError::new(
            ErrorCode::INVALID_PARAMS,
            "the argument names no code action",
        )))
        .boxed();
    };
    let ResolveItem::Action { title, .. } = &data.item else {
        return std::future::ready(Err(ResponseError::new(
            ErrorCode::INVALID_PARAMS,
            "the argument names no code action",
        )))
        .boxed();
    };
    let title = title.clone();
    if available::<ExecuteCommandRequest>(state)
        && let Err(error) = require_apply_edit(state)
    {
        return std::future::ready(Err(error)).boxed();
    }
    let Some(computed) = resolve_edit::<ExecuteCommandRequest>(state, data, Vec::new()) else {
        return std::future::ready(Ok(Value::Null)).boxed();
    };
    let marks_refactorings = state.client.filter().negotiated().edit_metadata;
    let client = state.client.clone();
    async move { send_edit(&client, title, computed.await?, marks_refactorings).await }.boxed()
}

/// A direct command may be sent without having been offered an action.
/// Both action commands require the client's edit application capability.
pub(crate) fn require_apply_edit(state: &ServerState) -> Result<(), ResponseError> {
    if state.client.filter().negotiated().apply_edit {
        Ok(())
    } else {
        Err(ResponseError::new(
            ErrorCode::REQUEST_FAILED,
            "the editor does not support applying workspace edits",
        ))
    }
}

/// Send the edit of the action titled `title` with `workspace/applyEdit`,
/// and tell the user when the client rejects it (REQ-9871).
pub(crate) async fn send_edit(
    client: &Client,
    title: String,
    ActionEdit { edit, refactoring }: ActionEdit,
    marks_refactorings: bool,
) -> Result<Value, ResponseError> {
    let applied = client
        .request::<ApplyWorkspaceEditRequest>(ApplyWorkspaceEditParams {
            label: Some(title.clone()),
            edit,
            metadata: edit_metadata(refactoring, marks_refactorings),
        })
        .await
        .map_err(|e| {
            ResponseError::new(
                ErrorCode::REQUEST_FAILED,
                format!("the editor didn't answer the edit: {e}"),
            )
        })?;
    if !applied.applied {
        let reason = applied
            .failure_reason
            .map_or_else(String::new, |reason| format!(": {reason}"));
        let _ = client.notify::<ShowMessageNotification>(ShowMessageParams {
            kind: MessageType::Error,
            message: format!("{title} didn't complete; the editor rejected its edit{reason}"),
        });
    }
    Ok(Value::Null)
}

#[derive(Clone)]
pub(crate) struct ActionEdit {
    edit: WorkspaceEdit,
    refactoring: bool,
}

/// A cached action can arrive before semantic analysis is ready. Only a
/// runnable request can interpret a missing document as invalid input.
pub(crate) fn resolve_edit<R: Request>(
    state: &mut ServerState,
    data: ResolveData,
    placeholders: Vec<SmolStr>,
) -> Option<impl Future<Output = Result<ActionEdit, ResponseError>> + Send + 'static + use<R>> {
    if !available::<R>(state) {
        return None;
    }
    let uri = data.document();
    let cx = EditContext::of(state).with_placeholders(placeholders);
    let shown = Shown::of(state, &uri);
    let format = FormatRequest::new(state, &uri, None);
    let fixes = state.fixes;
    let computed = on_document::<R, _, _>(state, &uri, None, move |db, document, _| {
        let file = document.workspace()?;
        let Some(fix) = current_fix(fixes, db, file, &data, || shown.report(db), &|| {
            format.options().imports
        }) else {
            return Some(Err(ResponseError::new(
                ErrorCode::CONTENT_MODIFIED,
                "the document no longer offers this action",
            )));
        };
        Some(
            workspace_edit(fixes, db, file, &fix, &format.options(), &cx).map(|edit| ActionEdit {
                edit,
                refactoring: fix.kind().is_refactoring(),
            }),
        )
    });
    Some(async move {
        computed.await?.ok_or_else(|| {
            ResponseError::new(ErrorCode::INVALID_PARAMS, "the action's document is gone")
        })?
    })
}

/// The edit that applies `fix` to `file`: its validated transaction
/// (ADR-0454), its text laid out by `options`, as the client's
/// `WorkspaceEdit`.
fn workspace_edit(
    fixes: FixRegistry,
    db: &VlieDatabase,
    file: SourceFile,
    fix: &FixData,
    options: &FormatOptions,
    cx: &EditContext,
) -> Result<WorkspaceEdit, ResponseError> {
    let transaction = fixes
        .compute_fix(db, file, fix, options)
        .map_err(crate::edits::transaction_error)?;
    crate::edits::to_workspace_edit(db, &transaction, cx)
}

/// Select only server diagnostics in the range (REQ-1467). Count occurrences
/// across the whole file, including those before and after the selection.
fn shown_in(
    report: &FileReport,
    requested: TextRange,
) -> (Vec<Diagnostic>, Vec<(&LspDiagnostic, ActionAnchor)>) {
    let mut counts = FxHashMap::default();
    let mut selected = Vec::new();
    for (diagnostic, sent) in report.sources.iter().zip(&report.items) {
        let key = (diagnostic.code(), diagnostic.args.as_ref());
        let count = counts.entry(key).or_insert(0usize);
        if diagnostic.range.intersect(requested).is_some() {
            selected.push((diagnostic, sent, *count));
        }
        *count += 1;
    }
    selected
        .into_iter()
        .filter_map(|(diagnostic, sent, ordinal)| {
            let code = diagnostic.code();
            let count = counts.get(&(code, diagnostic.args.as_ref()))?;
            let anchor = ActionAnchor {
                code: code.into(),
                args: diagnostic.args.to_vec(),
                ordinal: u32::try_from(ordinal).ok()?,
                count: u32::try_from(*count).ok()?,
            };
            Some((diagnostic.clone(), (sent, anchor)))
        })
        .unzip()
}

/// Import removal needs all stages' findings. Organizing also removes
/// duplicates, so it needs a complete report even with no unused imports.
fn needs_complete_report(fix: &FixData) -> bool {
    match fix {
        FixData::OrganizeImports { .. } | FixData::RemoveImport { .. } => true,
        FixData::FixAll { fixes } => fixes
            .iter()
            .any(|fix| matches!(fix, FixData::RemoveImport { .. })),
        _ => false,
    }
}

fn permitted_actions(
    report: &FileReport,
    actions: Vec<OfferedAction>,
) -> impl Iterator<Item = OfferedAction> + use<> {
    let partial = report.partial;
    actions
        .into_iter()
        .filter(move |action| !partial || !needs_complete_report(&action.data))
}

/// Re-offer only the anchored quick fix or whole-file action. A declaration
/// rewrite carries a symbol that its provider resolves on the current text.
pub(crate) fn current_fix(
    fixes: FixRegistry,
    db: &VlieDatabase,
    file: SourceFile,
    data: &ResolveData,
    report: impl FnOnce() -> FileReport,
    layout: &dyn Fn() -> ImportLayout,
) -> Option<FixData> {
    let ResolveItem::Action { title, fix, anchor } = &data.item else {
        return None;
    };
    let needs_complete = needs_complete_report(fix);
    if matches!(
        fix,
        FixData::AddOverride { .. }
            | FixData::ExtractLocal { .. }
            | FixData::RemoveParameter { .. }
            | FixData::MoveParameter { .. }
            | FixData::ChangeSignature { .. }
    ) || (data.is_current(file.content(db)) && !needs_complete)
    {
        return Some(fix.clone());
    }
    let report = report();
    if report.partial && needs_complete {
        return None;
    }
    let all = report.sources.as_slice();
    let diagnostics = match fix.kind() {
        ActionKind::QuickFix => std::slice::from_ref(anchor.as_ref()?.locate(all)?),
        ActionKind::OrganizeImports | ActionKind::FixAll => &[],
        _ => return None,
    };
    let actions = fixes.code_actions(
        db,
        file,
        &Listing {
            range: None,
            diagnostics,
            shown: all,
            wanted: &|kind| kind == fix.kind(),
            layout,
        },
    );
    permitted_actions(&report, actions)
        .find(|action| &action.title == title)
        .map(|action| action.data)
}

/// Register the code action handlers.
pub fn register(router: &mut Router<ServerState>) {
    router.request::<CodeActionRequest, _>(|state, params| {
        let uri = params.text_document.uri.clone();
        let range = params.range;
        let only: Option<Vec<String>> = params.context.only.as_ref().map(|kinds| {
            kinds
                .iter()
                .filter_map(|kind| serde_json::to_value(kind).ok()?.as_str().map(str::to_owned))
                .collect()
        });
        let Some(delivery) = Delivery::of(state) else {
            return futures::future::Either::Right(std::future::ready(Ok(Some(Vec::new()))));
        };
        // An editor asks on its own to decide on a light bulb, which shows
        // no source action (REQ-9940).
        let automatic =
            params.context.trigger_kind == Some(CodeActionTriggerKind::Automatic) && only.is_none();
        let cx = EditContext::of(state);
        let shown = Shown::of(state, &uri);
        let format = FormatRequest::new(state, &uri, None);
        let fixes = state.fixes;
        let negotiated = state.client.filter().negotiated();
        let applies_edits = negotiated.apply_edit;
        let takes_input = negotiated.input_request;
        futures::future::Either::Left(on_document::<CodeActionRequest, _, _>(
            state,
            &params.text_document.uri,
            None,
            move |db, document, text| {
                // A library document is read-only, so it has nothing to fix.
                let Some(file) = document.workspace() else {
                    return Some(Vec::new());
                };
                let start = text.offset(range.start);
                let end = text.offset(range.end);
                let requested = TextRange::new(start.min(end), start.max(end));
                let report = shown.report(db);
                let (diagnostics, sent) = shown_in(&report, requested);
                let content = file.content(db);
                let hash = vlie_common::ContentHash::of(content);
                let wanted = |kind| {
                    wanted(only.as_deref(), kind)
                        && !(report.partial && kind == ActionKind::OrganizeImports)
                        && !(automatic && wanted(Some(&["source".to_owned()]), kind))
                };
                // Only an eager edit and the organize-imports offer need the
                // file's format settings.
                let options = std::cell::LazyCell::new(|| format.options());
                let actions = fixes.code_actions(
                    db,
                    file,
                    &Listing {
                        range: Some(requested),
                        diagnostics: &diagnostics,
                        shown: &report.sources,
                        wanted: &wanted,
                        layout: &|| options.imports,
                    },
                );
                let actions = permitted_actions(&report, actions)
                    .filter_map(|action| {
                        let trigger = action.diagnostic.and_then(|i| sent.get(i));
                        let data = ResolveData::new(
                            &uri,
                            &hash,
                            ResolveItem::Action {
                                title: action.title.clone(),
                                fix: action.data.clone(),
                                anchor: trigger.map(|(_, anchor)| anchor.clone()),
                            },
                        );
                        let data = data.to_value()?;
                        let mut value = json!({
                            "title": action.title,
                            "kind": action.kind.as_str(),
                            "data": data,
                        });
                        // The capability filter drops it for a client
                        // without `isPreferredSupport` (REQ-9933).
                        if action.preferred {
                            value["isPreferred"] = json!(true);
                        }
                        // The diagnostic exactly as the client was sent it.
                        if let Some((diagnostic, _)) = trigger {
                            value["diagnostics"] = json!([diagnostic]);
                        }
                        // An action that needs an input prompt is withheld from
                        // editors that cannot prompt or apply edits.
                        if fixes.requires_input_prompt(db, file, &action.data)
                            && (!applies_edits || !takes_input)
                        {
                            return None;
                        }
                        // An action that needs answers computes its edit
                        // only once the user gave them, and sends it itself.
                        let asks = !fixes.options(db, file, &action.data).is_empty();
                        if asks {
                            if !applies_edits {
                                return None;
                            }
                            value.as_object_mut()?.remove("data");
                            value["command"] = json!({
                                "title": action.title,
                                "command": REFACTOR_WITH_OPTIONS,
                                "arguments": [data],
                            });
                        }
                        match delivery {
                            _ if asks => {}
                            Delivery::Resolve => {}
                            Delivery::Command => {
                                value["command"] = json!({
                                    "title": action.title,
                                    "command": APPLY_ACTION,
                                    "arguments": [data],
                                });
                            }
                            // An action whose edit can't be made isn't
                            // offered.
                            Delivery::Eager => {
                                let edit =
                                    workspace_edit(fixes, db, file, &action.data, &options, &cx)
                                        .ok()?;
                                value["edit"] = serde_json::to_value(edit).ok()?;
                            }
                        }
                        serde_json::from_value::<CodeAction>(value)
                            .ok()
                            .map(CodeActionResponse::CodeAction)
                    })
                    .collect::<Vec<_>>();
                Some(actions)
            },
        ))
    });

    router.request::<CodeActionResolveRequest, _>(|state, mut action| {
        let resolved = (Delivery::of(state) == Some(Delivery::Resolve) && action.edit.is_none())
            .then(|| ResolveData::from_value(action.data.as_ref()))
            .flatten()
            .and_then(|data| resolve_edit::<CodeActionResolveRequest>(state, data, Vec::new()));
        async move {
            if let Some(resolved) = resolved {
                action.edit = Some(resolved.await?.edit);
            }
            Ok(action)
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_delivery_requires_a_form_the_client_can_apply() {
        for (caps, expected) in [
            (json!({}), None),
            (
                json!({"workspace": {"applyEdit": true}, "textDocument": {"codeAction": {
                    "dataSupport": true, "resolveSupport": {"properties": ["edit"]}
                }}}),
                Some(Delivery::Command),
            ),
            (
                json!({"textDocument": {"codeAction": {
                    "codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix"]}}
                }}}),
                Some(Delivery::Eager),
            ),
        ] {
            let state = ServerState::for_test();
            state.client.filter().set_client(caps);
            assert_eq!(Delivery::of(&state), expected);
        }
    }

    #[tokio::test]
    async fn direct_action_commands_require_apply_edit_support() {
        let mut state = ServerState::for_test();
        state
            .workspace
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let data = ResolveData::new(
            &gen_lsp_types::Uri::from("file:///A.java"),
            &vlie_common::ContentHash::of("class A {}"),
            ResolveItem::Action {
                title: "Import".to_owned(),
                fix: FixData::AddImport { fqn: "p.A".into() },
                anchor: None,
            },
        )
        .to_value()
        .unwrap();
        let arguments = [data];
        let apply_error = apply(&mut state, &arguments).await.unwrap_err();
        assert_eq!(apply_error.code, ErrorCode::REQUEST_FAILED);
        let option_error = crate::refactor_options::run(&mut state, &arguments)
            .await
            .unwrap_err();
        assert_eq!(option_error.code, ErrorCode::REQUEST_FAILED);
    }

    #[test]
    fn partial_reports_refuse_import_removal_at_offer_and_resolve() {
        use gen_lsp_types::Uri;
        use vlie_common::{ContentHash, DiagnosticKind};
        use vlie_salsa::TestDb;

        let text = "import java.util.List;\n\nclass A {}\n";
        let (db, file) = TestDb::single_java(text);
        let unused = Diagnostic::new(DiagnosticKind::UnusedImport, TextRange::up_to(22.into()));
        let report = FileReport {
            sources: vec![unused],
            ..FileReport::empty()
        };
        let layout = || FormatOptions::default().imports;
        let offer = |report: &FileReport| {
            let actions = vlie_service::fixes::code_actions(
                db.db(),
                file,
                None,
                &report.sources,
                &report.sources,
                &|_| true,
                &layout,
            );
            permitted_actions(report, actions).collect::<Vec<_>>()
        };
        let complete = offer(&report);
        assert!(complete.iter().any(|action| matches!(
            &action.data,
            FixData::OrganizeImports { remove, .. } if remove.len() == 1
        )));
        assert!(
            complete
                .iter()
                .any(|action| matches!(action.data, FixData::RemoveImport { .. }))
        );
        assert!(
            complete
                .iter()
                .any(|action| matches!(action.data, FixData::FixAll { .. }))
        );

        let partial = FileReport {
            partial: true,
            ..report.clone()
        };
        assert!(offer(&partial).is_empty());
        for action in complete
            .iter()
            .filter(|action| needs_complete_report(&action.data))
        {
            for offered_text in [text, "class A {}"] {
                let data = ResolveData::new(
                    &Uri::from("file:///A.java"),
                    &ContentHash::of(offered_text),
                    ResolveItem::Action {
                        title: action.title.clone(),
                        fix: action.data.clone(),
                        anchor: action.diagnostic.map(|_| ActionAnchor {
                            code: DiagnosticKind::UnusedImport.code().into(),
                            args: Vec::new(),
                            ordinal: 0,
                            count: 1,
                        }),
                    },
                );
                assert_eq!(
                    current_fix(
                        FixRegistry::default(),
                        db.db(),
                        file,
                        &data,
                        || report.clone(),
                        &layout
                    ),
                    Some(action.data.clone())
                );
                assert!(
                    current_fix(
                        FixRegistry::default(),
                        db.db(),
                        file,
                        &data,
                        || partial.clone(),
                        &layout
                    )
                    .is_none(),
                    "{} from {offered_text:?}",
                    action.title
                );
            }
        }
    }

    /// REQ-9872: a refactoring's edit is marked for a client that reads edit
    /// metadata, and no other edit is.
    #[test]
    fn only_a_refactoring_is_marked_and_only_where_supported() {
        assert_eq!(
            edit_metadata(true, true),
            Some(WorkspaceEditMetadata {
                is_refactoring: Some(true)
            })
        );
        assert_eq!(edit_metadata(true, false), None);
        assert_eq!(edit_metadata(false, true), None);
    }

    /// `refactor` asks for every refactoring kind and no other.
    #[test]
    fn refactor_names_every_refactoring() {
        let only = ["refactor".to_owned()];
        for kind in [
            ActionKind::Extract,
            ActionKind::Inline,
            ActionKind::Rewrite,
            ActionKind::Move,
        ] {
            assert!(wanted(Some(&only), kind), "{kind:?}");
        }
        assert!(!wanted(Some(&only), ActionKind::QuickFix));
        assert!(!wanted(
            Some(&["refactor.extract".to_owned()]),
            ActionKind::Move
        ));
    }
}
