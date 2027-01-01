// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The text a file's organize-imports action gives (`REQ-9931`).

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_salsa::{Db, SourceFile, VlieDatabase};

use super::import::import_candidates;
use super::{CodeActionKind, code_actions, compute_code_action, unused_imports};
use crate::formatting::FormatOptions;
use crate::imports::{ImportBlock, declares_top_level};

/// The imports organizing adds to a file.
pub(super) struct MissingImports {
    /// The qualified names to import.
    pub(super) add: Vec<SmolStr>,
    /// Whether no name stays unresolved once they are imported.
    pub(super) complete: bool,
}

/// The types that resolve the unresolved type names of the Java file `file`,
/// each the only one its file can import under the name; a name with several
/// candidates gets none, because picking one could bind the wrong type.
pub(super) fn missing_imports(
    db: &dyn Db,
    file: SourceFile,
    block: &ImportBlock,
    shown: &[Diagnostic],
) -> MissingImports {
    let importable = |d: &&Diagnostic| {
        matches!(
            d.kind,
            DiagnosticKind::UnresolvedTypeRef | DiagnosticKind::UnresolvedQualifierSegment
        )
    };
    let mut names: Vec<&Diagnostic> = shown
        .iter()
        .filter(importable)
        .filter(|_| file.language(db) == Language::Java)
        .filter(|d| d.args.first().is_some_and(|name| !name.contains('.')))
        .collect();
    names.sort_by(|a, b| a.args.first().cmp(&b.args.first()));
    names.dedup_by(|a, b| a.args.first() == b.args.first());
    let mut add = Vec::new();
    let mut resolved = FxHashSet::default();
    for diagnostic in names {
        let Some(name) = diagnostic.args.first() else {
            continue;
        };
        let candidates = import_candidates(db, file, None, diagnostic.kind, diagnostic.range, name);
        let [candidate] = candidates.as_slice() else {
            continue;
        };
        if block.conflicting(name, &candidate.fqn).is_some() || declares_top_level(db, file, name) {
            continue;
        }
        add.push(candidate.fqn.clone());
        resolved.insert(name);
    }
    let complete = shown
        .iter()
        .filter(|d| d.kind.is_unresolved_name())
        .all(|d| importable(&d) && d.args.first().is_some_and(|name| resolved.contains(name)));
    MissingImports { add, complete }
}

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
    db: &VlieDatabase,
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
        &|kind| kind == CodeActionKind::OrganizeImports,
        &layout,
    );
    let action = actions.first()?;
    let transaction = compute_code_action(db, file, &action.data, options).ok()?;
    let edits = &transaction.file_edits.first()?.edits;
    Some(crate::transaction::apply(file.content(db), edits))
}
