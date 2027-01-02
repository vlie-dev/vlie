// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declarations behind a resolved member: its kind, its source and its body.

use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::{DeclKind, FieldScope, MemberDeclKind};
use vlie_hir_queries::{FunctionLoc, MemberId};
use vlie_item_tree::{FunctionItem, Item, MemberItem};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use crate::context::InferenceContext;

/// Whether `member_index` of `owner` is a static class value (static field/property/enum constant).
pub fn is_class_static_value<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    if vlie_hir_queries::is_local_or_anonymous(ctx.db, owner) {
        let members = vlie_hir_queries::local_or_anon_members(ctx.db, owner);
        return match members
            .as_deref()
            .and_then(|items| items.get(member_index as usize))
        {
            Some(MemberItem::Field(f)) => FieldScope::StaticOnly.allows_field(f.modifiers),
            Some(MemberItem::Property(p)) => {
                FieldScope::StaticOnly.allows_property(DeclKind::Class, p.modifiers)
            }
            Some(MemberItem::EnumConstant(_)) => true,
            _ => false,
        };
    }
    let decl = ctx.type_decl(owner);
    decl.member(ctx.db, member_index)
        .is_some_and(|m| !FieldScope::InstanceOnly.allows_member(decl.kind(ctx.db), &m))
}

/// Whether `member_index` of `owner` is a property or field value.
pub fn member_is_value<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    if let Some(members) = vlie_hir_queries::local_or_anon_members(ctx.db, owner) {
        return matches!(
            members.get(member_index as usize),
            Some(MemberItem::Property(_) | MemberItem::Field(_))
        );
    }
    ctx.type_decl(owner)
        .member(ctx.db, member_index)
        .is_some_and(|member| {
            matches!(
                member.kind,
                MemberDeclKind::Property { .. } | MemberDeclKind::Field { .. }
            )
        })
}

/// The body of `member`, which `view` lists: of a class the workspace
/// declares, or a method of a local or an anonymous one. `None` for a member
/// of a class file, and for any other member of a local or an anonymous
/// class.
pub fn member_function<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Option<FunctionLoc<'db>> {
    if vlie_hir_queries::is_local_or_anonymous(db, member.owner) {
        return vlie_hir_queries::inner_member_function(db, member.owner, member.index);
    }
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let file = db.lookup_file(file)?;
    let declarations = vlie_declaration_index::declarations_in(db, view, file);
    let loc =
        vlie_declaration_index::locate_class_path(declarations, &member.owner.fqn(db).class_path)?;
    Some(
        vlie_inference_interface::body_inference_hooks::declared_member_function(
            db,
            view,
            file,
            &loc,
            member.index,
        ),
    )
}

/// The function a source file declares as `name`, with that file.
pub fn source_function<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<(FileId, &'a FunctionItem)> {
    match *name {
        ResolvedName::TopLevelFn { file, item_index } => {
            let tree = ctx.declarations(ctx.db.lookup_file(file)?);
            match tree.items.get(item_index as usize)? {
                Item::Function(function) => Some((file, function)),
                _ => None,
            }
        }
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => {
            let DeclOrigin::Source(file) = owner.origin(ctx.db) else {
                return None;
            };
            let tree = ctx.declarations(ctx.db.lookup_file(file)?);
            if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) {
                return match tree.items.get(member_index as usize)? {
                    Item::Function(function) => Some((file, function)),
                    _ => None,
                };
            }
            let class = vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(ctx.db))?;
            match class.members.get(member_index as usize)? {
                MemberItem::Method(function) => Some((file, function)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The class member that a call of `function` is recorded as: a top-level
/// function is a member of its file's facade class. `None` for a name that
/// is no class's member, such as a local function.
pub fn called_member<'db>(
    ctx: &InferenceContext<'db>,
    function: &ResolvedName<'db>,
) -> Option<(TypeId<'db>, u32)> {
    match *function {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => Some((owner, member_index)),
        ResolvedName::TopLevelFn { file, item_index } => ctx
            .db
            .lookup_file(file)
            .and_then(|sf| vlie_declaration_index::source_facade(ctx.db, sf))
            .map(|facade| (facade, item_index)),
        _ => None,
    }
}

/// `functions`, each once, sorted by interned id, so two sets compare equal
/// exactly when they hold the same functions.
pub(crate) fn sorted_functions<'db>(
    mut functions: Vec<FunctionLoc<'db>>,
) -> Box<[FunctionLoc<'db>]> {
    use salsa::plumbing::AsId;
    functions.sort_unstable_by_key(|f| f.as_id());
    functions.dedup();
    functions.into_boxed_slice()
}
