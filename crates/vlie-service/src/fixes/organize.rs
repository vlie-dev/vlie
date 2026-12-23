// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The text a file's organize-imports action gives (`REQ-9931`).

use vlie_common::Diagnostic;
use vlie_salsa::{Db, SourceFile};

use super::{ActionKind, code_actions, compute_fix, unused_imports};
use crate::formatting::FormatOptions;

/// The unused imports organizing may remove. A file with an unresolved name
/// keeps every import, because the import that would resolve the name may be
/// the one the file lost, and the analysis can't tell it from an unused one.
pub(super) fn removable_imports(shown: &[Diagnostic]) -> Vec<(u32, u32)> {
    if shown.iter().any(|d| d.kind.is_unresolved_name()) {
        return Vec::new();
    }
    unused_imports(shown)
}

/// The text of `file` with its import block organized, laid out by
/// `options`, or `None` when the block is organized already or the file
/// can't be organized. `shown` holds the diagnostics of `file` (REQ-9931).
pub fn organized_text(
    db: &dyn Db,
    file: SourceFile,
    shown: &[Diagnostic],
    options: &FormatOptions,
) -> Option<String> {
    let layout = || options.imports;
    let actions = code_actions(
        db,
        file,
        None,
        &[],
        shown,
        &|kind| kind == ActionKind::OrganizeImports,
        &layout,
    );
    let action = actions.first()?;
    let transaction = compute_fix(db, file, &action.data, options).ok()?;
    let edits = &transaction.file_edits.first()?.edits;
    Some(crate::transaction::apply(file.content(db), edits))
}
