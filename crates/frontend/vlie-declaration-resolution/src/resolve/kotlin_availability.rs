// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Availability of declarations at a Kotlin compilation’s API version.

use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};
use crate::types::ResolvedName;

/// Whether member `member_index` of `owner` is available to `from_file` at
/// `use_site` under the compilation's effective Kotlin API version.
///
/// Always returns `true` for non-Kotlin readers.
pub fn is_kotlin_member_available<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    member_index: u32,
    from_file: FileId,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> bool {
    let Some(sf) = db.lookup_file(from_file) else {
        return true;
    };
    if !sf.language(db).is_kotlin() {
        return true;
    }
    let api = vlie_salsa::kotlin_api_version(db, from_file);
    if let DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. } = owner.origin(db)
        && let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner)
    {
        return members
            .get(member_index as usize)
            .is_none_or(|member| local_member_available_at(db, file, member, api, use_site));
    }
    vlie_declaration_index::type_decl_from(db, from_file, owner)
        .member_kotlin_api_availability(db, member_index)
        .available_at(api, use_site)
}

/// Whether `candidate` is available at the Kotlin API version effective for
/// `from_file` for `use_site`.
///
/// Always returns `true` for non-Kotlin readers and for non-callable
/// declarations (classifiers, locals, packages, errors). Callable declarations
/// annotated with `@SinceKotlin("V")` (without `@WasExperimental`) or carrying
/// a hidden `API_VERSION` requirement in bytecode metadata are hidden from
/// resolution when the bound applying to `use_site` exceeds the compilation's
/// effective API version.
pub fn is_kotlin_callable_available_at<'db>(
    db: &'db dyn Db,
    candidate: &ResolvedName<'db>,
    from_file: FileId,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> bool {
    let Some(sf) = db.lookup_file(from_file) else {
        return true;
    };
    if !sf.language(db).is_kotlin() {
        return true;
    }
    let api = vlie_salsa::kotlin_api_version(db, from_file);
    match *candidate {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => is_kotlin_member_available(db, owner, member_index, from_file, use_site),
        ResolvedName::TopLevelFn { file, item_index } => {
            vlie_declaration_index::top_level_fn_api_availability(db, file, item_index)
                .available_at(api, use_site)
        }
        ResolvedName::ScriptProperty { file, item_index } => {
            vlie_declaration_index::script_property_api_availability(db, file, item_index)
                .available_at(api, use_site)
        }
        ResolvedName::Type(_)
        | ResolvedName::Local(_)
        | ResolvedName::Captured { .. }
        | ResolvedName::Package(_)
        | ResolvedName::Error => true,
    }
}

/// [`is_kotlin_callable_available_at`] for an ordinary read or call
/// ([`vlie_declaration_index::KotlinApiUseSite::Read`]).
pub fn is_kotlin_callable_available<'db>(
    db: &'db dyn Db,
    candidate: &ResolvedName<'db>,
    from_file: FileId,
) -> bool {
    is_kotlin_callable_available_at(
        db,
        candidate,
        from_file,
        vlie_declaration_index::KotlinApiUseSite::Read,
    )
}

/// Whether `member` of a local or anonymous class `file` declares is
/// available at `api` for `use_site`.
fn local_member_available_at(
    db: &dyn Db,
    file: FileId,
    member: &vlie_item_tree::MemberItem,
    api: vlie_core::KotlinVersion,
    use_site: vlie_declaration_index::KotlinApiUseSite,
) -> bool {
    match member {
        vlie_item_tree::MemberItem::Method(m) => {
            vlie_declaration_index::source_api_availability(db, file, &m.annotations)
                .available_at(api, use_site)
        }
        vlie_item_tree::MemberItem::Constructor(c) => {
            vlie_declaration_index::source_api_availability(db, file, &c.annotations)
                .available_at(api, use_site)
        }
        vlie_item_tree::MemberItem::Property(p) => {
            vlie_declaration_index::source_property_api_availability(
                db,
                file,
                &p.annotations,
                &p.accessors,
            )
            .available_at(api, use_site)
        }
        vlie_item_tree::MemberItem::EnumConstant(ec) => {
            vlie_declaration_index::source_api_availability(db, file, &ec.annotations)
                .available_at(api, use_site)
        }
        _ => true,
    }
}

