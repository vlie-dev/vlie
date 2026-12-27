// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type queries used by reference resolution and completion contexts.

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, TypeId};
use vlie_types::{Type, TypeKind};

/// The class a type names, looking through arrays.
pub fn class_of<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<TypeId<'db>> {
    // A capture has its upper bound's class (JLS 4.9).
    let mut ty = ty;
    loop {
        match ty.capture_upper_bound(db).kind(db) {
            TypeKind::Applied { base, .. } => return Some(*base),
            TypeKind::Array(element) => ty = *element,
            _ => return None,
        }
    }
}

/// Every supertype of `tid`, at any depth, as `view` reads a library class.
pub fn all_supertypes<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Vec<TypeId<'db>> {
    let mut seen: FxHashSet<TypeId<'db>> = FxHashSet::default();
    let mut queue = vec![tid];
    let mut out = Vec::new();
    while let Some(next) = queue.pop() {
        for sup in vlie_infer::direct_supertypes(db, view, next) {
            if seen.insert(sup) {
                out.push(sup);
                queue.push(sup);
            }
        }
    }
    out
}
