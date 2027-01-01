// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The completion list and its client-negotiated item forms.

use gen_lsp_types::{
    Command, CompletionItem, CompletionItemKind, CompletionItemTextEdit, CompletionList,
    CompletionRequest, CompletionResponse, InsertTextFormat, InsertTextMode, TextEdit,
};
use vlie_ide_completion::CompletionKind;

use crate::convert::Converter;
use crate::executor::on_document_superseding;
use crate::resolve::{ResolveData, ResolveItem};
use crate::router::Router;
use crate::server::ServerState;

use super::overlaps;

fn kind(kind: CompletionKind) -> CompletionItemKind {
    match kind {
        CompletionKind::Method => CompletionItemKind::Method,
        CompletionKind::Function => CompletionItemKind::Function,
        CompletionKind::Field => CompletionItemKind::Field,
        CompletionKind::Property => CompletionItemKind::Property,
        CompletionKind::Variable | CompletionKind::Parameter => CompletionItemKind::Variable,
        CompletionKind::Class | CompletionKind::TypeAlias => CompletionItemKind::Class,
        CompletionKind::Interface => CompletionItemKind::Interface,
        CompletionKind::Enum => CompletionItemKind::Enum,
        CompletionKind::EnumMember => CompletionItemKind::EnumMember,
        CompletionKind::Module => CompletionItemKind::Module,
        CompletionKind::Keyword => CompletionItemKind::Keyword,
        CompletionKind::Snippet => CompletionItemKind::Snippet,
    }
}

/// Register the completion list request.
pub(super) fn register(router: &mut Router<ServerState>) {
    router.request::<CompletionRequest, _>(|state, params| {
        let at = params.text_document_position_params;
        let snippets = state.client.filter().negotiated().completion_snippets;
        let adjusts_indentation = state
            .client
            .filter()
            .negotiated()
            .completion_adjust_indentation;
        let lazy_imports = state
            .client
            .filter()
            .negotiated()
            .completion_resolve_imports;
        let uri = at.text_document.uri.clone();
        let uris = state.uri_mapper();
        let boosts = state.recency.boosts();
        let format = crate::formatting::FormatRequest::new(state, &uri, None);
        let ticket = state.completions.begin(&at.text_document.uri);
        #[cfg(feature = "test-utils")]
        let hold = parking_lot::Mutex::new(state.completions.hold_next.take());
        let completed = on_document_superseding::<CompletionRequest, _, _>(
            state,
            &at.text_document.uri,
            Ok(None),
            ticket,
            move |db, document, text, cancel| {
                // A library document is read-only, so nothing is typed in it.
                let Some(file) = document.workspace() else {
                    return Ok(None);
                };
                #[cfg(feature = "test-utils")]
                hold_first_run(&hold, db, cancel);
                if cancel.is_cancelled() {
                    return Ok(None);
                }
                let mut found = vlie_ide_completion::completion(db, file, text.offset(at.position));
                // Recency is applied after scoring, outside the queries.
                boosts.apply(&mut found.items);
                if cancel.is_cancelled() {
                    return Ok(None);
                }
                let content = file.content(db);
                let hash = vlie_core::ContentHash::of(content);
                // A client using literal insertion needs the existing line
                // indentation on a stub's continuation lines.
                let literal_line = std::cell::LazyCell::new(|| {
                    let prefix = content
                        .get(..usize::from(found.replace.start()))
                        .unwrap_or_default();
                    let line = prefix.rsplit(['\n', '\r']).next().unwrap_or_default();
                    let indent = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
                    format!("\n{indent}")
                });
                // Read only for an import made now.
                let options = std::cell::LazyCell::new(|| format.options());
                let replace = text.range(found.replace);
                let mut convert = Converter::new(db, &uris, text.encoding);
                let mut items = Vec::with_capacity(found.items.len());
                for (rank, mut item) in found.items.into_iter().enumerate() {
                    if cancel.is_cancelled() {
                        return Ok(None);
                    }
                    let accepted = item.symbol.as_ref().and_then(|symbol| {
                        Some(Command {
                            title: "Remember the accepted completion".to_owned(),
                            command: crate::recency::ACCEPTED.to_owned(),
                            arguments: Some(vec![serde_json::to_value(symbol).ok()?]),
                            tooltip: None,
                        })
                    });
                    // An override stub is laid out by the file's settings.
                    let is_stub = item.stub.is_some();
                    if is_stub
                        && let Some(stub) = vlie_ide_completion::override_insertion(
                            db,
                            file,
                            found.replace,
                            &item,
                            &options,
                        )
                    {
                        item.snippet = Some(stub.snippet);
                        item.insert = Some(stub.text);
                    }
                    let snippet = item.snippet.filter(|_| snippets);
                    let is_snippet = snippet.is_some();
                    let mut new_text = snippet
                        .or(item.insert)
                        .unwrap_or_else(|| item.label.to_string());
                    if is_stub && !adjusts_indentation {
                        new_text = new_text.replace('\n', literal_line.as_str());
                    }
                    // The import is a validated transaction of this one
                    // file. A client that resolves additional edits gets
                    // it on resolve, for the item the user picks; any
                    // other gets it now, and an item whose import the
                    // transaction refuses isn't offered, since its name
                    // alone wouldn't resolve.
                    let lazy_import = item
                        .import
                        .as_ref()
                        .filter(|_| lazy_imports)
                        .map(|fqn| fqn.to_string());
                    let import = match item.import.as_ref().filter(|_| !lazy_imports) {
                        Some(fqn) => {
                            match vlie_ide_edit::import_transaction(db, file, fqn, &options) {
                                Ok(transaction) => match transaction.file_edits.first() {
                                    Some(edit) => Some(vlie_lsp_session::edits::text_edits(
                                        &mut convert,
                                        edit,
                                    )?),
                                    None => None,
                                },
                                Err(_) => continue,
                            }
                        }
                        None => None,
                    };
                    // A template also deletes the expression it wraps.
                    let mut edits = import.unwrap_or_default();
                    if let Some(removed) = item.remove {
                        edits.insert(
                            0,
                            TextEdit {
                                range: text.range(removed),
                                new_text: String::new(),
                            },
                        );
                    }
                    if edits.iter().any(|edit| overlaps(edit.range, replace)) {
                        continue;
                    }
                    // A local's declaration is in this text; any other
                    // item is named by its symbol.
                    let local = item
                        .target
                        .as_ref()
                        .filter(|_| item.symbol.is_none())
                        .filter(|target| target.file == file.file_id(db))
                        .map(|target| u32::from(target.focus_range.start()));
                    let data = (item.symbol.is_some() || local.is_some() || lazy_import.is_some())
                        .then(|| {
                            ResolveData::new(
                                &uri,
                                &hash,
                                ResolveItem::Completion {
                                    symbol: item.symbol.clone(),
                                    local,
                                    import: lazy_import,
                                },
                            )
                            .to_value()
                        })
                        .flatten();
                    #[expect(
                        deprecated,
                        reason = "REQ-9820 gives legacy clients the flag and modern clients the tag"
                    )]
                    items.push(CompletionItem {
                        label: item.label.to_string(),
                        kind: Some(kind(item.kind)),
                        deprecated: item.deprecated.then_some(true),
                        detail: item.detail,
                        // The server's own order, which the client keeps.
                        sort_text: Some(format!("{rank:04}")),
                        filter_text: Some(item.label.to_string()),
                        insert_text_format: Some(if is_snippet {
                            InsertTextFormat::Snippet
                        } else {
                            InsertTextFormat::PlainText
                        }),
                        text_edit: Some(CompletionItemTextEdit::TextEdit(TextEdit {
                            range: replace,
                            new_text,
                        })),
                        additional_text_edits: (!edits.is_empty()).then_some(edits),
                        command: accepted,
                        insert_text_mode: (is_stub && adjusts_indentation)
                            .then_some(InsertTextMode::AdjustIndentation),
                        data,
                        ..CompletionItem::default()
                    });
                }
                Ok(Some(CompletionResponse::CompletionList(CompletionList {
                    is_incomplete: found.incomplete,
                    item_defaults: None,
                    items,
                    ..CompletionList::default()
                })))
            },
        );
        async move { completed.await? }
    });
}

/// Hold one completion run until its superseding or Salsa cancellation.
#[cfg(feature = "test-utils")]
pub(super) fn hold_first_run(
    entered: &parking_lot::Mutex<
        Option<tokio::sync::oneshot::Sender<vlie_lsp_scheduling::superseding::CancelHandle>>,
    >,
    db: &vlie_salsa::VlieDatabase,
    cancel: &vlie_lsp_scheduling::superseding::CancelHandle,
) {
    use salsa::Database as _;

    // Only take the sender once. Release the lock before Salsa can unwind.
    let sender = entered.lock().take();
    let Some(sender) = sender else { return };
    let _ = sender.send(cancel.clone());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while !cancel.is_cancelled() && std::time::Instant::now() < deadline {
        db.unwind_if_revision_cancelled();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
