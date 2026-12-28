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
    closure(tid, |class| vlie_infer::direct_supertypes(db, view, class))
}

/// Every class `tid` takes members from, at any depth: [`all_supertypes`],
/// and for a Kotlin `view` the mapped Kotlin class of each Java class as well
/// ([`vlie_resolve::kotlin_side`]), which no clause states.
pub fn member_supertypes<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Vec<TypeId<'db>> {
    closure(tid, |class| {
        let mut above = vlie_infer::direct_supertypes(db, view, class);
        above.extend(vlie_resolve::kotlin_side(db, view, class));
        above
    })
}

/// Every class reached from `tid` through `direct`, `tid` itself left out
/// unless a cycle reaches it.
fn closure<'db>(
    tid: TypeId<'db>,
    direct: impl Fn(TypeId<'db>) -> Vec<TypeId<'db>>,
) -> Vec<TypeId<'db>> {
    let mut seen: FxHashSet<TypeId<'db>> = FxHashSet::default();
    let mut queue = vec![tid];
    let mut out = Vec::new();
    while let Some(next) = queue.pop() {
        for sup in direct(next) {
            if seen.insert(sup) {
                out.push(sup);
                queue.push(sup);
            }
        }
    }
    out
}
