// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code lenses (SPC-0268, ADR-0447): a references count above each type,
//! method, constructor, field and Kotlin property, and an implementations
//! count above each declaration another one can implement, in Java and
//! Kotlin.
//!
//! Listing reads the file's outline and the declarations' kinds and
//! modifiers; only a declaration that may be overridden but needn't be
//! costs a search there, to learn whether anything overrides it.
//! [`lens_targets`] runs find references or find implementations when the
//! editor resolves a lens.

use std::sync::{Arc, OnceLock};

use rowan::TextRange;
use vlie_core::FileId;
use vlie_declaration_types::DeclKind;
use vlie_hir_queries::DefKind;
use vlie_item_tree::Modifiers;
use vlie_salsa::{Db, Language, SourceFile, VlieDatabase};

use crate::structure::SymbolKind;
use crate::symbol::SymbolId;

/// What a lens counts.
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LensKind {
    /// The declaration's references (REQ-9837).
    References,
    /// The declarations that implement or override it (REQ-9939).
    Implementations,
}

/// One lens: what it counts, for which declaration, above which name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lens {
    /// The declaration's name.
    pub range: TextRange,
    /// What it counts.
    pub kind: LensKind,
    /// The declaration.
    pub symbol: SymbolId,
}

/// The lenses of `file`, in offset order.
pub fn code_lenses(db: &VlieDatabase, file: SourceFile) -> Vec<Lens> {
    if !crate::semantic(db) {
        return Vec::new();
    }
    let kotlin = file.language(db) != Language::Java;
    let view = crate::navigation::symbol_view(db, file);
    let mut lenses = Vec::new();
    // The outline, not the workspace symbols, which leave constructors out.
    let mut outline =
        crate::structure::document_symbols(db, &crate::document::SyntaxDocument::File(file));
    while let Some(declared) = outline.pop() {
        outline.extend(declared.children);
        if !matches!(
            declared.kind,
            SymbolKind::Class
                | SymbolKind::Interface
                | SymbolKind::Enum
                | SymbolKind::Record
                | SymbolKind::Annotation
                | SymbolKind::Object
                | SymbolKind::Method
                | SymbolKind::Function
                | SymbolKind::Constructor
                | SymbolKind::Field
                | SymbolKind::Property
        ) {
            continue;
        }
        let at = declared.selection_range.start();
        let Some(symbol) = crate::navigation::symbol_at(db, file, at) else {
            continue;
        };
        // A Kotlin constructor without its keyword has only the class's name,
        // and the class's lens counts its calls.
        if declared.kind == SymbolKind::Constructor && !matches!(symbol, DefKind::Constructor(_)) {
            continue;
        }
        let Some(id) = SymbolId::of_in(db, view, &symbol) else {
            continue;
        };
        lenses.push(Lens {
            range: declared.selection_range,
            kind: LensKind::References,
            symbol: id.clone(),
        });
        let shown = match implementable(db, &symbol, kotlin) {
            Implementable::No => false,
            Implementable::Always => true,
            Implementable::IfImplemented => {
                crate::implementation::is_implemented(db, view, &symbol)
            }
        };
        if shown {
            lenses.push(Lens {
                range: declared.selection_range,
                kind: LensKind::Implementations,
                symbol: id,
            });
        }
    }
    lenses.sort_by_key(|lens| lens.range.start());
    lenses
}

/// Reference lenses over the declarations in a read-only library document.
/// The identity retains the archive view, and its usage key spans copies.
pub fn library_code_lenses(
    db: &VlieDatabase,
    document: &crate::library::LibraryDocument,
) -> Vec<Lens> {
    if !crate::semantic(db) {
        return Vec::new();
    }
    let Some(view) = crate::library::document_view(db, document) else {
        return Vec::new();
    };
    let mut lenses: Vec<_> = crate::library::declaration_symbols(db, document)
        .into_iter()
        .filter_map(|(symbol, range)| {
            Some(Lens {
                range,
                kind: LensKind::References,
                symbol: SymbolId::of_in(db, view, &symbol)?,
            })
        })
        .collect();
    lenses.sort_by_key(|lens| lens.range.start());
    lenses.dedup();
    lenses
}

/// What a lens's count counts, as the places its command opens: the
/// references of `symbol`, its declaration left out, or its
/// implementations.
pub fn lens_targets(
    db: &VlieDatabase,
    symbol: &SymbolId,
    kind: LensKind,
) -> Vec<(FileId, TextRange)> {
    lens_targets_shared(db, symbol, kind).to_vec()
}

/// The exact targets of a lens. Reference lenses share a bounded memo of
/// their count and command locations, including a zero-result answer.
pub fn lens_targets_shared(
    db: &VlieDatabase,
    symbol: &SymbolId,
    kind: LensKind,
) -> Arc<[(FileId, TextRange)]> {
    if !crate::semantic(db) {
        return Arc::from([]);
    }
    if kind == LensKind::References {
        let slot = reference_lens_targets(db, LensSearch::new(db, symbol.clone()));
        if let Some(targets) = slot.get() {
            return targets.clone();
        }
        let targets = resolve_reference_targets(db, symbol);
        drop(slot.set(targets.clone()));
        return targets;
    }
    let Some(view) = symbol.view(db) else {
        return Arc::from([]);
    };
    let Some(resolved) = symbol.resolve(db) else {
        return Arc::from([]);
    };
    crate::implementation::implementations(db, view, &resolved)
        .into_iter()
        .map(|target| (target.file, target.focus_range))
        .collect()
}

#[salsa::interned]
struct LensSearch {
    #[returns(ref)]
    symbol: SymbolId,
}

/// Keep recently resolved lenses within the same memo budget as other
/// document features.
pub(super) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    reference_lens_targets::set_lru_capacity(db, cap);
}

/// A lens's locations depend on every file it might search. Reading these
/// inputs in one query keeps the revision check shared by all lenses.
/// Store attachment and completion-stat changes leave it unchanged.
#[salsa::tracked(no_eq)]
fn reference_target_revision(db: &dyn Db) {
    let _declarations = crate::declarations::workspace_declaration_fingerprint(db);
    if let Some(workspace) = db.workspace() {
        for &id in workspace.files(db).iter() {
            if let Some(file) = db.lookup_file(id) {
                let _inputs = (file.content(db), file.path(db), file.language(db));
            }
        }
    }
}

type LensTargets = Arc<[(FileId, TextRange)]>;

// SAFETY: `OnceLock<LensTargets>` owns only file ids and byte ranges, with
// no database-local handles or borrows. Filling it outside the query memoizes
// the exact answer for the tracked workspace revision without retaining
// dependencies on the evictable semantic index's walk.
#[salsa::tracked(lru = 128, no_eq, returns(clone), unsafe(non_salsa_values))]
fn reference_lens_targets(db: &dyn Db, search: LensSearch<'_>) -> Arc<OnceLock<LensTargets>> {
    reference_target_revision(db);
    if let Some(symbol) = search.symbol(db).resolve(db)
        && let Some(target) = crate::references::reference_declaration(db, &symbol)
        && let Some(file) = db.lookup_file(target.file)
    {
        // A file open outside the workspace still contributes its own uses.
        let _inputs = (file.content(db), file.path(db), file.language(db));
    }
    Arc::new(OnceLock::new())
}

fn resolve_reference_targets(db: &dyn Db, symbol: &SymbolId) -> LensTargets {
    let Some(view) = symbol.view(db) else {
        return Arc::from([]);
    };
    let Some(resolved) = symbol.resolve(db) else {
        return Arc::from([]);
    };
    let mut targets = Vec::new();
    crate::references::find_references_with_members_in(
        db,
        view,
        std::slice::from_ref(&resolved),
        false,
        &mut |batch| targets.extend(batch.iter().map(|(r, _)| (r.file, r.range))),
    );
    targets.into()
}

/// Whether a declaration gets an implementations lens.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Implementable {
    /// Nothing can override it.
    No,
    /// It must be implemented, so a count of zero tells the reader
    /// something: an interface, an abstract or Kotlin `sealed` class, an
    /// abstract method and an interface's instance method.
    Always,
    /// It may be overridden: a Java class or method that isn't `final`, a
    /// Kotlin `open` one, a Kotlin `override` that isn't `final`, and an
    /// enum, which the body of each of its constants extends. Its
    /// lens shows only when something overrides it, because nearly every
    /// Java declaration may be overridden, and a zero above each would bury
    /// the counts that matter.
    IfImplemented,
}

/// Whether another declaration can implement or override `symbol`, from a
/// file in Kotlin when `kotlin`, whose declarations are final by default.
fn implementable(db: &dyn Db, symbol: &DefKind<'_>, kotlin: bool) -> Implementable {
    let overridable = |modifiers: Modifiers| {
        if kotlin {
            modifiers.contains(Modifiers::OPEN)
                || (modifiers.contains(Modifiers::OVERRIDE)
                    && !modifiers.contains(Modifiers::FINAL))
        } else {
            !modifiers.contains(Modifiers::FINAL)
        }
    };
    match symbol {
        DefKind::Type(tid) => {
            let decl = vlie_declaration_index::type_decl(db, *tid);
            let modifiers = decl.modifiers(db);
            match decl.kind(db) {
                DeclKind::Interface | DeclKind::FunInterface => Implementable::Always,
                DeclKind::Class
                    if modifiers.contains(Modifiers::ABSTRACT)
                        || modifiers.contains(Modifiers::SEALED) =>
                {
                    Implementable::Always
                }
                DeclKind::Class if overridable(modifiers) => Implementable::IfImplemented,
                DeclKind::Enum => Implementable::IfImplemented,
                _ => Implementable::No,
            }
        }
        // A Kotlin property overrides as a method does.
        DefKind::Function(member) | DefKind::Property(member) => {
            let owner = vlie_declaration_index::type_decl(db, member.owner);
            let Some(decl) = owner.member(db, member.index) else {
                return Implementable::No;
            };
            let modifiers = decl.modifiers;
            if modifiers.contains(Modifiers::STATIC)
                || decl.visibility == vlie_item_tree::Visibility::Private
            {
                return Implementable::No;
            }
            let in_interface =
                matches!(owner.kind(db), DeclKind::Interface | DeclKind::FunInterface);
            if modifiers.contains(Modifiers::ABSTRACT) || in_interface {
                return Implementable::Always;
            }
            // A final class's methods can't be overridden, whatever they say.
            let owner_extendable = match owner.kind(db) {
                DeclKind::Class => {
                    let owner_modifiers = owner.modifiers(db);
                    owner_modifiers.contains(Modifiers::ABSTRACT)
                        || owner_modifiers.contains(Modifiers::SEALED)
                        || overridable(owner_modifiers)
                }
                DeclKind::Enum => true,
                _ => false,
            };
            if owner_extendable && overridable(modifiers) {
                Implementable::IfImplemented
            } else {
                Implementable::No
            }
        }
        _ => Implementable::No,
    }
}
