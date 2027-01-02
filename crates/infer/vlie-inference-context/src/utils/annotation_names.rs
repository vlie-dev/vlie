// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class-file annotation names against the dotted names of a configuration.

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{Db, TypeId};

use crate::context::InferenceContext;

/// Whether a class-file annotation binary name (`p.Outer$Inner` or `p.Ann$V1`)
/// matches a configured dotted FQN string (`p.Outer.Inner` or `p.Ann$V1`).
///
/// Fast-paths exact equality. When `binary_ann` contains `$`, resolves it in
/// `ctx.view` so nested annotations match their canonical dotted FQN while
/// top-level classes with literal `$` in their names do not collide with dotted
/// paths; falls back to `$` -> `.` replacement only when unresolved.
pub fn binary_annotation_matches(
    ctx: &InferenceContext<'_>,
    binary_ann: &str,
    target: &str,
) -> bool {
    if binary_ann == target {
        return true;
    }
    if !binary_ann.contains('$') {
        return false;
    }
    match binary_class(ctx.db, ctx.view, binary_ann) {
        Some(tid) => tid.fqn(ctx.db).display() == target,
        None => binary_ann.replace('$', ".") == target,
    }
}

/// The class that `view` has under the class-file name `binary_name`, whose
/// `$` can separate a nested class or belong to a name.
fn binary_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    binary_name: &str,
) -> Option<TypeId<'db>> {
    let (package, simple) = binary_name.rsplit_once('.').unwrap_or(("", binary_name));
    vlie_declaration_index::resolve_type_id_in_view(db, view, package, simple).or_else(|| {
        splits_at_dollar(simple).find_map(|(top, rest)| {
            let owner = vlie_declaration_index::resolve_type_id_in_view(db, view, package, top)?;
            nested_binary_class(db, view, owner, rest)
        })
    })
}

/// The class nested in `owner`, at any depth, under the rest `rest` of a
/// class-file name.
fn nested_binary_class<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    owner: TypeId<'db>,
    rest: &str,
) -> Option<TypeId<'db>> {
    vlie_declaration_index::declared_nested_type_id_in(db, view, owner, rest).or_else(|| {
        splits_at_dollar(rest).find_map(|(head, tail)| {
            let owner = vlie_declaration_index::declared_nested_type_id_in(db, view, owner, head)?;
            nested_binary_class(db, view, owner, tail)
        })
    })
}

/// The two sides of each `$` of `name` that has a name on both, leftmost
/// first.
fn splits_at_dollar(name: &str) -> impl Iterator<Item = (&str, &str)> {
    name.match_indices('$')
        .map(|(at, _)| (&name[..at], &name[at + 1..]))
        .filter(|(head, tail)| !head.is_empty() && !tail.is_empty())
}
