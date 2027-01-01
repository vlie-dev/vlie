// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inline completion over the ranked candidates.

use gen_lsp_types::{
    InlineCompletionItem, InlineCompletionRequest, InlineCompletionResponse, InsertText,
};

use crate::executor::on_document;
use crate::router::Router;
use crate::server::ServerState;

/// Register the inline completion request.
pub(super) fn register(router: &mut Router<ServerState>) {
    router.request::<InlineCompletionRequest, _>(|state, params| {
        let at = params.text_document_position_params;
        let selected = params.context.selected_completion_info;
        let boosts = state.recency.boosts();
        on_document::<InlineCompletionRequest, _, _>(
            state,
            &at.text_document.uri,
            None,
            move |db, document, text| {
                let file = document.workspace()?;
                let mut found = vlie_ide_completion::completion(db, file, text.offset(at.position));
                boosts.apply(&mut found.items);
                let found = vlie_ide_completion::inline_suggestion(found)?;
                let range = text.range(found.replace);
                if selected.as_ref().is_some_and(|selected| {
                    selected.range != range
                        || !found.text.starts_with(&selected.text)
                        || found.text.len() == selected.text.len()
                }) {
                    return None;
                }
                Some(InlineCompletionResponse::InlineCompletionItemList(vec![
                    InlineCompletionItem {
                        insert_text: InsertText::String(found.text),
                        filter_text: None,
                        range: Some(range),
                        command: None,
                    },
                ]))
            },
        )
    });
}
