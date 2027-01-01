// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-process confirmation of references by their owned usage keys.

use std::sync::{Arc, OnceLock};

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_salsa::{Db, SourceFile};

use vlie_ide_invalidation::declarations::workspace_declaration_fingerprint;
use crate::references::{ReferenceKind, file_references};
use crate::symbol::index_key;

struct KeyedReference {
    key: SmolStr,
    range: TextRange,
    kind: ReferenceKind,
}

/// One slot per file, valid while its own text and the workspace declaration
/// fingerprint hold. Those are the same inputs that validate a workspace-stamped
/// persisted usage list. The slot owns only ranges and stable keys, so an edit
/// to another file's body need not revalidate the inference graph of every
/// file already confirmed by a reference search.
// SAFETY: `OnceLock<Box<[KeyedReference]>>` owns only stable keys, byte ranges,
// and reference kinds, with no database-local handles or borrows. Filling it
// memoizes the value for the tracked inputs after complete index computation.
#[salsa::tracked(lru = 4096, returns(clone), no_eq, unsafe(non_salsa_values))]
fn confirmed_references(db: &dyn Db, file: SourceFile) -> Arc<OnceLock<Box<[KeyedReference]>>> {
    let _inputs = (
        file.content(db),
        file.language(db),
        file.path(db),
        vlie_salsa::resolve_target_versions(db, file.file_id(db)),
        workspace_declaration_fingerprint(db),
    );
    Arc::new(OnceLock::new())
}

pub(super) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    confirmed_references::set_lru_capacity(db, cap);
}

/// Search the file's confirmed references. The only cold work here is the
/// shared semantic reference extraction and projection to stable keys; the
/// receiver and expected-type contexts needed by completion are irrelevant.
pub(super) fn for_key(
    db: &dyn Db,
    file: SourceFile,
    key: &str,
    mut emit: impl FnMut(TextRange, ReferenceKind),
) -> bool {
    let slot = confirmed_references(db, file);
    let cached = slot.get().is_some();
    if !cached {
        let view = crate::navigation::symbol_view(db, file);
        let index = file_references(db, file);
        let mut references = Vec::new();
        for (symbol, uses) in index.iter() {
            let Some(key) = index_key(db, view, symbol) else {
                continue;
            };
            references.extend(uses.iter().map(|&(range, kind)| KeyedReference {
                key: key.clone(),
                range,
                kind,
            }));
        }
        references.sort_unstable_by(|a, b| {
            (&a.key, a.range.start(), a.range.end(), a.kind as u8).cmp(&(
                &b.key,
                b.range.start(),
                b.range.end(),
                b.kind as u8,
            ))
        });
        // A concurrent search may have confirmed the same file. Either
        // complete result is valid for this slot's tracked inputs.
        drop(slot.set(references.into_boxed_slice()));
    }
    if let Some(references) = slot.get() {
        let start = references.partition_point(|reference| reference.key.as_str() < key);
        for reference in references[start..].iter().take_while(|r| r.key == key) {
            emit(reference.range, reference.kind);
        }
    }
    cached
}
