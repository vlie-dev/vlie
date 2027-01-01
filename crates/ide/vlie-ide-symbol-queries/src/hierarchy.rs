// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration, the type hierarchy and the call hierarchy (ADR-0446), read
//! from results the core already has: the multiplatform index, the types'
//! own supertypes and their reverse edges, and find references.

pub use vlie_analysis::body_classes::{anonymous_at, body_class_at, body_class_target};

use rowan::TextSize;
use smol_str::SmolStr;
use vlie_hir_queries::DefKind;
use vlie_salsa::{Db, FqName, SourceFile, TypeId, VlieDatabase};

use crate::navigation::{Destination, symbol_at, symbols_at};
use crate::references::ReferenceKind;
use crate::structure::SymbolKind;

pub use vlie_inference_bodies::{warm_subtypes, workspace_subtypes as subtypes};

/// One entry of a type or call hierarchy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HierarchyItem {
    /// The name the editor shows.
    pub name: SmolStr,
    /// What it declares.
    pub kind: SymbolKind,
    /// The qualified name of the type that holds it, or its package.
    pub detail: SmolStr,
    /// Where it is declared: in a workspace file, or in a library class's
    /// document (ADR-0448).
    pub target: Destination,
    /// Its identity, which a later request resolves it from (ADR-0455), or
    /// `None` for a local or anonymous class, which only the position of
    /// its selection names ([`body_class_at`]).
    pub symbol: Option<crate::symbol::SymbolId>,
}

/// The type the name at `offset` declares or names, or the local or
/// anonymous class [`body_class_at`] finds there when no name does.
pub fn type_at<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    offset: TextSize,
) -> Option<TypeId<'db>> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullyParsed {
        return None;
    }
    match symbol_at(db, file, offset) {
        Some(DefKind::Type(tid)) => Some(tid),
        Some(DefKind::TypeAlias(loc)) => crate::navigation::alias_class(db, file, loc),
        _ => body_class_at(db, file, offset),
    }
}

/// Format an [`FqName`] as a dotted string.
pub fn dotted(fqn: &FqName) -> SmolStr {
    let mut out = String::from(fqn.package.as_str());
    for segment in fqn.class_path.iter() {
        if !out.is_empty() {
            out.push('.');
        }
        out.push_str(segment);
    }
    out.into()
}

/// The direct supertypes of `tid`, its superclass first (REQ-9849). A type
/// hierarchy belongs to no document's compilation, so a library class's
/// come from the pool's first copy (ADR-0571).
pub fn supertypes<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
    vlie_inference_bodies::direct_supertypes(db, vlie_declaration_index::ClassViewKey::POOL, tid)
}

/// The methods, constructors or Kotlin properties the name at `offset`
/// declares or names ([`symbols_at`]): a property's accessors are calls,
/// which run its getter's and setter's bodies.
pub fn callables_at<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    offset: TextSize,
) -> Vec<DefKind<'db>> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return Vec::new();
    }
    symbols_at(db, file, offset)
        .into_iter()
        .filter(is_callable)
        .collect()
}

/// Whether `symbol` is code a call runs: a method, a constructor or a Kotlin
/// property.
pub fn is_callable(symbol: &DefKind<'_>) -> bool {
    matches!(
        symbol,
        DefKind::Function(_) | DefKind::Constructor(_) | DefKind::Property(_)
    )
}

/// Whether a use of `symbol` as `kind` calls it.
pub fn is_call(symbol: &DefKind<'_>, kind: ReferenceKind) -> bool {
    match kind {
        ReferenceKind::Read | ReferenceKind::Operator => true,
        ReferenceKind::Write => is_callable(symbol),
        _ => false,
    }
}
