// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scope-aware subtype helper shared with detached inference entry points.

use rustc_hash::FxHashSet;
use vlie_salsa::Db;
use vlie_type_model::Type;
use vlie_type_relations::SubtypeChecker;
use vlie_type_views::type_keys::collect_type_variable_owners;

/// Whether `sub` is a subtype of `sup` in code that has their type variables
/// in scope, where each stands for one unknown type.
pub fn is_subtype_in_scope<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    sub: Type<'db>,
    sup: Type<'db>,
) -> bool {
    let mut owners = FxHashSet::default();
    for ty in [sub, sup] {
        collect_type_variable_owners(db, ty, &mut owners);
    }
    SubtypeChecker::with_distinct_rigid(db, view, owners).is_subtype(sub, sup)
}
