// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Completion, adapted from `vlie-ide-completion` (SPC-0300).
//!
//! Each item replaces the typed prefix through a text edit and carries its
//! import as an additional edit. A postfix template also deletes the
//! expression before its dot through an additional edit, so its text edit
//! stays on the cursor's line and matches its filter text. Its
//! [`ResolveData`](crate::resolve::ResolveData) names the symbol it
//! inserts, or a local's declaration in the same text, so
//! `completionItem/resolve` fills the documentation lazily, in the
//! requesting document's language.
//!
//! A newer completion request for a document supersedes the one in flight
//! for it (REQ-1355), through the executor's `Superseding` tracker that
//! `ServerState::completions` holds.
//!
//! Inline completion offers the first-ranked candidate as inline text
//! (REQ-9836), through `vlie_ide_completion::inline_suggestion` on the same boosted list.

use gen_lsp_types::Range;

use crate::router::Router;
use crate::server::ServerState;

mod inline;
mod list;
mod resolve;

/// LSP text edits can touch at either end, but they cannot overlap or
/// insert two strings at the same position. Normalize ranges returned by
/// the client before checking either case.
pub fn overlaps(a: Range, b: Range) -> bool {
    let a = Range::new(a.start.min(a.end), a.start.max(a.end));
    let b = Range::new(b.start.min(b.end), b.start.max(b.end));
    a == b || (a.start < b.end && b.start < a.end)
}

/// Register the completion handlers.
pub fn register(router: &mut Router<ServerState>) {
    inline::register(router);
    list::register(router);
    resolve::register(router);
}
