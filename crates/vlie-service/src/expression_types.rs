// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The types inference gives source that writes none: an expression, a
//! property whose value or getter decides its type, and a function whose
//! expression body does.

use rowan::TextRange;
use vlie_def::MemberItem;
use vlie_hir::{ExprId, FunctionLoc, MemberId};
use vlie_salsa::{Db, DeclOrigin, SourceFile};
use vlie_types::Type;

/// The type inference gave the smallest expression around `range`.
pub(crate) fn expression_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    range: TextRange,
) -> Option<Type<'db>> {
    smallest_expression(db, file, range, |func, expr| {
        vlie_infer::inference(db, func).expr_types.get(expr)
    })
}

/// The type that `typed` gives the smallest expression around `range` that it
/// gives one.
pub(crate) fn smallest_expression<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    range: TextRange,
    mut typed: impl FnMut(FunctionLoc<'db>, ExprId<'db>) -> Option<Type<'db>>,
) -> Option<Type<'db>> {
    let mut best: Option<(TextRange, Type<'db>)> = None;
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        let body_base = vlie_hir::body_base_offset(db, func);
        for (ptr, &expr) in body.source_map.expr_sources() {
            let found = ptr.file_range(body_base);
            if found.contains_range(range)
                && best.as_ref().is_none_or(|(r, _)| found.len() < r.len())
                && let Some(ty) = typed(func, expr)
            {
                best = Some((found, ty));
            }
        }
    }
    Some(best?.1)
}

/// The type inference gives the Kotlin member `member`, as `view` lists its
/// class's members, whose declaration writes none: a property, or a function
/// with an expression body.
pub(crate) fn inferred_member_type<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Option<Type<'db>> {
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return match vlie_hir::inner_member_function(db, member.owner, member.index) {
            Some(function) => vlie_infer::fn_inferred_return_type(db, function),
            None => inferred_property_type(db, member),
        };
    };
    let file = db
        .lookup_file(file)
        .filter(|file| file.language(db).is_kotlin())?;
    let tree = vlie_def::declarations_in(db, view, file);
    // A top-level declaration is an item of its own.
    let (loc, index) = match vlie_def::locate_class_path(tree, &member.owner.fqn(db).class_path) {
        Some(loc) => (loc, member.index),
        None => (vlie_def::ItemLoc::top_level(member.index), 0),
    };
    vlie_infer::inferred_member_return_type(db, view, file, &loc, index)
}

/// The value or getter body that supplies an omitted property type.
pub(crate) fn inferred_property_type<'db>(
    db: &'db dyn Db,
    member: MemberId<'db>,
) -> Option<Type<'db>> {
    use vlie_hir::{InnerClass, InnerMember, InnerStep};
    let body = match member.owner.origin(db) {
        DeclOrigin::Source(file) => {
            let tree = vlie_def::queries::item_tree(db, db.lookup_file(file)?);
            if let Some(loc) = vlie_def::locate_class_path(tree, &member.owner.fqn(db).class_path) {
                let class = vlie_def::navigate_class_item(tree, &loc)?;
                let MemberItem::Property(p) = class.members.get(member.index as usize)? else {
                    return None;
                };
                if p.has_value() {
                    FunctionLoc::of_member(db, file, loc, member.index)
                } else {
                    FunctionLoc::accessor(db, file, loc, member.index, false)
                }
            } else {
                let vlie_def::Item::Property(p) = tree.items.get(member.index as usize)? else {
                    return None;
                };
                let loc = vlie_def::ItemLoc::top_level(member.index);
                if p.has_value() {
                    FunctionLoc::of_member(db, file, loc, 0)
                } else {
                    FunctionLoc::accessor(db, file, loc, 0, false)
                }
            }
        }
        DeclOrigin::Anonymous { .. } | DeclOrigin::Local { .. } => {
            let (declaring, index) = vlie_hir::declaring_body(db, member.owner)?;
            let items = vlie_hir::local_or_anon_members(db, member.owner)?;
            let MemberItem::Property(p) = items.get(member.index as usize)? else {
                return None;
            };
            let ordinal = items[..member.index as usize]
                .iter()
                .filter(|item| matches!(item, MemberItem::Property(_)))
                .count() as u32;
            let class = match member.owner.origin(db) {
                DeclOrigin::Anonymous { .. } => InnerClass::Anonymous(index),
                _ => InnerClass::Local(index),
            };
            let member = if p.has_value() {
                InnerMember::Property(ordinal)
            } else {
                InnerMember::Accessor {
                    property: ordinal,
                    setter: false,
                }
            };
            declaring.child(db, InnerStep { class, member })
        }
        _ => return None,
    };
    vlie_infer::property_type_from_body(db, body)
}
