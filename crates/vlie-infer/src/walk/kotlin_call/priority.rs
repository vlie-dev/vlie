// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Low priority in overload resolution: a declaration that a call means only
//! where no other one applies, on any level of the scope tower.

use std::cell::Cell;

use vlie_resolve::ResolvedName;
use vlie_salsa::DeclOrigin;

use crate::context::InferenceContext;
use crate::walk::bare_call::Names;

type Accepts<'a, 'db> = &'a dyn Fn(&ResolvedName<'db>) -> bool;

/// The declarations of the nearest scope level with one that `accepts`
/// takes, where `search` walks the levels for a given condition. A level
/// whose only such declarations have low priority is passed over for a
/// farther one, unless there is none.
pub(in crate::walk) fn by_priority<'db>(
    ctx: &InferenceContext<'db>,
    accepts: Accepts<'_, 'db>,
    search: &dyn Fn(Accepts<'_, 'db>) -> Names<'db>,
) -> Names<'db> {
    let passed_over = Cell::new(false);
    let names = search(&|name| {
        accepts(name) && {
            let low = has_low_priority(ctx, name);
            passed_over.set(passed_over.get() || low);
            !low
        }
    });
    if names.is_empty() && passed_over.get() {
        search(accepts)
    } else {
        names
    }
}

/// Whether the declaration `name` is annotated
/// `kotlin.internal.LowPriorityInOverloadResolution`: one that a call means
/// only where no other declaration applies, in its scope level or in a
/// farther one.
pub(in crate::walk) fn has_low_priority<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> bool {
    let db = ctx.db;
    let is_marker = |package: &str, class: &str| {
        package == "kotlin.internal" && class == "LowPriorityInOverloadResolution"
    };
    let Some((owner, index)) = crate::walk::call::called_member(ctx, name) else {
        return false;
    };
    let member;
    let annotations = match crate::walk::extension::source_function(ctx, name) {
        Some((_, function)) => &function.annotations,
        None => {
            member = ctx.type_decl(owner).member(db, index);
            let Some(member) = &member else {
                return false;
            };
            &member.annotations
        }
    };
    if annotations.is_empty() {
        return false;
    }
    let DeclOrigin::Source(file) = owner.origin(db) else {
        // A class file records the annotation's own name.
        return annotations.iter().any(|annotation| {
            let package: Vec<_> = annotation
                .qualifier
                .iter()
                .flatten()
                .map(|segment| segment.as_str())
                .collect();
            is_marker(&package.join("."), annotation.name.as_str())
        });
    };
    let Some(file) = db.lookup_file(file) else {
        return false;
    };
    let imports = vlie_resolve::file_import_map(db, file);
    annotations.iter().any(|annotation| {
        let written = vlie_def::TypeRef::named(
            annotation.qualifier.clone().unwrap_or_default(),
            annotation.name.clone(),
        );
        vlie_resolve::resolve_type_ref_to_id(db, &imports, &written).is_some_and(|class| {
            let fqn = class.fqn_ref(db);
            matches!(&*fqn.class_path, [name] if is_marker(fqn.package.as_str(), name.as_str()))
        })
    })
}
