// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lazy completion documentation and import resolution.

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{
    CompletionItemTextEdit, CompletionResolveRequest, Documentation, MarkupContent, MarkupKind,
};

use crate::convert::Converter;
use crate::executor::on_document;
use crate::resolve::{ResolveData, ResolveItem};
use crate::router::Router;
use crate::server::ServerState;

use super::overlaps;

/// Register the completion item resolve request.
pub(super) fn register(router: &mut Router<ServerState>) {
    router.request::<CompletionResolveRequest, _>(|state, mut item| {
        let lazy_imports = state
            .client
            .filter()
            .negotiated()
            .completion_resolve_imports
            && item.additional_text_edits.is_none();
        let documentation_missing = item.documentation.is_none();
        let data = ResolveData::from_value(item.data.as_ref());
        let uris = state.uri_mapper();
        let format = data
            .as_ref()
            .map(|data| crate::formatting::FormatRequest::new(state, &data.document(), None));
        let resolved = data.zip(format).map(|(data, format)| {
            on_document::<CompletionResolveRequest, _, _>(
                state,
                &data.document(),
                None,
                move |db, document, text| {
                    let file = document.workspace()?;
                    let ResolveItem::Completion {
                        symbol,
                        local,
                        import,
                    } = &data.item
                    else {
                        return None;
                    };
                    let documentation = if !documentation_missing {
                        None
                    } else if let Some(symbol) = symbol {
                        // A symbol resolves on any text, until it's gone.
                        symbol
                            .view(db)
                            .zip(symbol.resolve(db))
                            .and_then(|(view, symbol)| {
                                vlie_ide_declaration_rendering::hover::symbol_documentation(
                                    db,
                                    view,
                                    &symbol,
                                    file.language(db),
                                )
                            })
                    } else {
                        // A local's offset means nothing on a changed text.
                        local
                            .filter(|_| data.is_current(file.content(db)))
                            .and_then(|offset| {
                                vlie_ide_declaration_rendering::hover(db, file, offset.into())
                            })
                            .map(|found| found.markdown)
                    };
                    // The import is made on the text as it is now, which the
                    // client applies the edit to.
                    let import = import
                        .as_ref()
                        .filter(|_| lazy_imports)
                        .map(|fqn| {
                            let transaction =
                                vlie_ide_edit::import_transaction(db, file, fqn, &format.options())
                                    .map_err(vlie_lsp_session::edits::transaction_error)?;
                            let mut convert = Converter::new(db, &uris, text.encoding);
                            transaction
                                .file_edits
                                .first()
                                .map(|edit| vlie_lsp_session::edits::text_edits(&mut convert, edit))
                                .transpose()
                        })
                        .transpose()
                        .map(Option::flatten);
                    Some(import.map(|import| (documentation, import)))
                },
            )
        });
        async move {
            if let Some(resolved) = resolved
                && let Some(result) = resolved.await?
            {
                let (documentation, import) = result?;
                let conflicts = |range| {
                    import
                        .as_ref()
                        .is_some_and(|edits| edits.iter().any(|edit| overlaps(edit.range, range)))
                };
                let conflicting = match &item.text_edit {
                    Some(CompletionItemTextEdit::TextEdit(edit)) => conflicts(edit.range),
                    Some(CompletionItemTextEdit::InsertReplaceEdit(edit)) => {
                        conflicts(edit.insert) || conflicts(edit.replace)
                    }
                    None => false,
                };
                if conflicting {
                    return Err(ResponseError::new(
                        ErrorCode::CONTENT_MODIFIED,
                        "the completion import overlaps its replacement range",
                    ));
                }
                if let Some(markdown) = documentation {
                    item.documentation = Some(Documentation::MarkupContent(MarkupContent {
                        kind: MarkupKind::Markdown,
                        value: markdown,
                    }));
                }
                if import.is_some() {
                    item.additional_text_edits = import;
                }
            }
            Ok(item)
        }
    });
}
