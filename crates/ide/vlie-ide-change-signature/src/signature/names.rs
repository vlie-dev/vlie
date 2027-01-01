// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether every Java file takes the method's name where the change writes it.

use rowan::{TextRange, TextSize};
use salsa::Database as _;
use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_parse_queries::ast::java::make::NameContext;
use vlie_salsa::{Db, SourceFile, VlieDatabase};

use super::clash::ResolvedSignature;
use super::family::FamilyMember;
use crate::navigation::def_target;
use crate::refactor::change_signature::Refusal;
use crate::references::find_references;
use crate::rename::{fits_java_slot, name_slot};

/// Where `at` is in `file`, for a message.
pub(super) fn place(db: &dyn Db, file: SourceFile, at: TextSize) -> SmolStr {
    let line = file.content(db)[..usize::from(at)].matches('\n').count() + 1;
    format_smolstr!("{}:{line}", file.path(db))
}

/// Checks the method's name at each declaration, call, reference and import
/// that gets it, by the release of the Java file that holds it: from Java 14
/// on, no call without a qualifier can name `yield` (JLS 3.9).
///
/// # Errors
/// Returns [`Refusal::InvalidOption`] naming the first place that can't have
/// the name.
pub(super) fn check_written_names<'db>(
    db: &'db VlieDatabase,
    family: &[FamilyMember<'db>],
    sig: &ResolvedSignature<'db>,
) -> Result<(), Refusal> {
    let name = &sig.new_name;
    let check = |file: SourceFile, range: TextRange, slot: NameContext| {
        if file.language(db) != Language::Java || fits_java_slot(db, file, slot, name) {
            return Ok(());
        }
        let place = place(db, file, range.start());
        Err(Refusal::InvalidOption(match slot {
            NameContext::UnqualifiedMethod => format_smolstr!(
                "the call at {place} can't name `{name}` without a qualifier in its Java release"
            ),
            _ => format_smolstr!("`{name}` isn't an identifier at {place} in its Java release"),
        }))
    };
    for entry in family.iter().filter(|entry| !entry.is_constructor) {
        db.unwind_if_revision_cancelled();
        let declared = def_target(db, &entry.symbol).ok_or(Refusal::SyntaxError)?;
        // The kept overload calls the changed method by its name alone.
        if sig.keep_delegating_overload && entry.is_root {
            check(
                entry.file,
                declared.focus_range,
                NameContext::UnqualifiedMethod,
            )?;
        }
        if !sig.name_changed {
            continue;
        }
        check(entry.file, declared.focus_range, NameContext::Ordinary)?;
        // A kept overload keeps its callers, but not those through `super`,
        // which name the method after a qualifier.
        if sig.keep_delegating_overload {
            continue;
        }
        for reference in find_references(db, &entry.symbol, false) {
            let Some(file) = db.lookup_file(reference.file) else {
                continue;
            };
            let root = vlie_parse_queries::queries::full_cst(db, file).cst();
            let slot = name_slot(&root, reference.range, &entry.symbol);
            check(file, reference.range, slot)?;
        }
    }
    Ok(())
}
