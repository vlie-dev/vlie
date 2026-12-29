// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type queries used by reference resolution and completion contexts.

use std::collections::VecDeque;

use rustc_hash::FxHashSet;
use vlie_salsa::{Db, TypeId};
use vlie_types::{Type, TypeKind};

/// The class a type names, looking through arrays, platform types, and
/// typealiases.
pub fn class_of<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<TypeId<'db>> {
    // A capture has its upper bound's class (JLS 4.9).
    let mut ty = ty;
    let mut seen: FxHashSet<Type<'db>> = FxHashSet::default();
    while seen.insert(ty) {
        match ty.capture_upper_bound(db).kind(db) {
            TypeKind::Applied { base, .. } => return Some(*base),
            TypeKind::Array(element) => ty = *element,
            TypeKind::Flexible { lower, .. } => ty = *lower,
            TypeKind::Alias { expansion, .. } => ty = *expansion,
            _ => return None,
        }
    }
    None
}

/// Every supertype of `tid`, at any depth, nearest first, as `view` reads a
/// library class.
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

/// Every class reached from `tid` through `direct` in breadth-first order,
/// `tid` itself left out unless a cycle reaches it.
fn closure<'db>(
    tid: TypeId<'db>,
    direct: impl Fn(TypeId<'db>) -> Vec<TypeId<'db>>,
) -> Vec<TypeId<'db>> {
    let mut seen: FxHashSet<TypeId<'db>> = FxHashSet::default();
    let mut queue = VecDeque::from([tid]);
    let mut out = Vec::new();
    while let Some(next) = queue.pop_front() {
        for sup in direct(next) {
            if seen.insert(sup) {
                out.push(sup);
                queue.push_back(sup);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closure_visits_supertypes_breadth_first_and_handles_cycles() {
        let db = vlie_salsa::TestDb::new();
        let tid = |name: &str| {
            TypeId::new(
                db.db(),
                vlie_salsa::DeclOrigin::Bytecode,
                vlie_salsa::FqName::new(
                    smol_str::SmolStr::new("p"),
                    vec![smol_str::SmolStr::new(name)].into_boxed_slice(),
                ),
            )
        };
        let (a, b, c, d, e) = (tid("A"), tid("B"), tid("C"), tid("D"), tid("E"));
        // Diamond + cycle: A -> [B, C], B -> [D], C -> [E, A], D -> [E], E -> [A].
        let got = closure(a, |node| {
            if node == a {
                vec![b, c]
            } else if node == b {
                vec![d]
            } else if node == c {
                vec![e, a]
            } else if node == d {
                vec![e]
            } else if node == e {
                vec![a]
            } else {
                Vec::new()
            }
        });
        assert_eq!(got, vec![b, c, d, e, a]);
    }

    #[test]
    fn class_of_unwraps_flexible_and_alias_types() {
        let db = vlie_salsa::TestDb::new();
        let db_ref = db.db();
        let target = TypeId::new(
            db_ref,
            vlie_salsa::DeclOrigin::Bytecode,
            vlie_salsa::FqName::new(
                smol_str::SmolStr::new("p"),
                vec![smol_str::SmolStr::new("Target")].into_boxed_slice(),
            ),
        );
        let applied = Type::new(
            db_ref,
            TypeKind::Applied {
                base: target,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        );
        let flexible = Type::new(
            db_ref,
            TypeKind::Flexible {
                lower: applied,
                upper: applied,
            },
            vlie_types::Nullability::NotNull,
        );
        let alias = Type::new(
            db_ref,
            TypeKind::Alias {
                alias_id: target,
                expansion: flexible,
            },
            vlie_types::Nullability::NotNull,
        );
        assert_eq!(class_of(db_ref, flexible), Some(target));
        assert_eq!(class_of(db_ref, alias), Some(target));
    }
}
