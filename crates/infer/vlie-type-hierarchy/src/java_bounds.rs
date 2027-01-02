// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validated Java upper-bound expansion and nominal readability checks shared
//! by switch enhancement classification, switch label checking, switch
//! exhaustiveness coverage, castability, and record-pattern instantiation.

use rustc_hash::FxHashMap;
use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::DeclKind;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{Type, TypeKind};

use crate::declared_bounds::{bound_is_erroneous, declared_bounds_as_written};
use crate::supertypes::object_type;

/// Whether a nominal `TypeId` has a readable declaration in `view`.
///
/// Rejects `DeclOrigin::Error`, missing source/bytecode declarations, local
/// classes whose declaring file or item is absent, and anonymous classes whose
/// declaring file or lowering record is absent.
pub fn nominal_type_is_readable<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    base: TypeId<'db>,
) -> bool {
    match base.origin_ref(db) {
        DeclOrigin::Anonymous { file, .. } => {
            db.lookup_file(*file).is_some()
                && vlie_hir_queries::declaring_body(db, base).is_some_and(|(func, idx)| {
                    vlie_hir_queries::function_body(db, func)
                        .body
                        .anonymous_classes
                        .get(idx as usize)
                        .is_some()
                })
        }
        DeclOrigin::Local { file, .. } => {
            db.lookup_file(*file).is_some()
                && vlie_hir_queries::local_class_item(db, base).is_some()
        }
        DeclOrigin::Source(file) => {
            db.lookup_file(*file).is_some()
                && vlie_declaration_index::type_decl_in(db, view, base).kind(db) != DeclKind::Error
        }
        DeclOrigin::Bytecode => {
            vlie_declaration_index::type_decl_in(db, view, base).kind(db) != DeclKind::Error
        }
        _ => false,
    }
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Visit {
    Active,
    Done,
}

enum Step<'db> {
    Enter(Type<'db>),
    Leave(Type<'db>),
}

/// Expands a Java type through flexible wrappers, captures, type-parameter
/// upper bounds, and intersections into a deduplicated left-to-right list of
/// concrete leaf types (`Applied`, `Array`, or `Primitive`).
///
/// Preserving left-to-right order keeps the JLS 4.6 erasure bound first
/// (`leaves[0]`). Returns `None` on active-path cycles, erroneous bounds
/// (JLS 4.4), capture placeholders, empty intersections, error types,
/// unreadable nominal origins, or unsupported type kinds.
pub fn expand_java_upper_bounds<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Option<Vec<Type<'db>>> {
    let mut stack = vec![Step::Enter(ty)];
    let mut state: FxHashMap<Type<'db>, Visit> = FxHashMap::default();
    let mut leaves: Vec<Type<'db>> = Vec::new();
    while let Some(step) = stack.pop() {
        let cur = match step {
            Step::Leave(done) => {
                state.insert(done, Visit::Done);
                continue;
            }
            Step::Enter(cur) => cur,
        };
        match state.get(&cur) {
            Some(Visit::Active) => return None,
            Some(Visit::Done) => continue,
            None => {}
        }
        state.insert(cur, Visit::Active);
        stack.push(Step::Leave(cur));
        if cur.has_error(db) {
            return None;
        }
        match cur.kind(db) {
            TypeKind::Flexible { lower, .. } => stack.push(Step::Enter(*lower)),
            TypeKind::Captured { .. } => {
                let upper = cur.captured_upper(db)?;
                stack.push(Step::Enter(upper));
            }
            TypeKind::TypeParam { owner, index } => {
                if Type::decode_capture_placeholder(*index).is_some() {
                    return None;
                }
                let bounds = declared_bounds_as_written(db, view, *owner, *index)?;
                if bound_is_erroneous(db, view, *owner, &bounds) {
                    return None;
                }
                if bounds.is_empty() {
                    stack.push(Step::Enter(object_type(db, view)));
                } else {
                    for bound in bounds.into_iter().rev() {
                        stack.push(Step::Enter(bound));
                    }
                }
            }
            TypeKind::Intersection(parts) => {
                if parts.is_empty() {
                    return None;
                }
                for &part in parts.iter().rev() {
                    stack.push(Step::Enter(part));
                }
            }
            TypeKind::Applied { base, .. } => {
                if !nominal_type_is_readable(db, view, *base) {
                    return None;
                }
                if !leaves.contains(&cur) {
                    leaves.push(cur);
                }
            }
            TypeKind::Array(_) | TypeKind::Primitive(_) => {
                if !leaves.contains(&cur) {
                    leaves.push(cur);
                }
            }
            _ => return None,
        }
    }
    (!leaves.is_empty()).then_some(leaves)
}
