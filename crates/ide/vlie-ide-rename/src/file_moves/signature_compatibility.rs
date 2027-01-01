// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Signature-compatibility and checked-exception helpers shared by file-move
//! validation and signature refactorings.

use std::sync::Arc;

use vlie_declaration_index::ClassViewKey;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::MemberId;
use vlie_item_tree::{ConstructorItem, FunctionItem, MemberItem, Modifiers, TypeRef};
use vlie_name_resolution::FileImportMap;
use vlie_salsa::{Db, DeclOrigin, SourceFile};
use vlie_type_model::{Type, TypeKind};

use vlie_ide_symbol_queries::implementation::{all_supertypes, class_of};
use vlie_ide_symbol_queries::navigation::{body_member_item, symbol_view, type_decl};

/// Whether `member` can be called with `arguments` arguments, by their number.
pub(super) fn takes<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    member: MemberId<'db>,
    arguments: usize,
    kotlin: bool,
) -> bool {
    let (_, parameters) =
        vlie_ide_declaration_rendering::render::call_parameters(db, view, member, kotlin);
    let declared = type_decl(db, view, member.owner).member(db, member.index);
    let (variadic, optional) = declared.map_or((true, true), |declared| {
        let params = match &declared.kind {
            MemberDeclKind::Method { params, .. } | MemberDeclKind::Constructor { params, .. } => {
                &params[..]
            }
            _ => &[],
        };
        (
            declared.modifiers.contains(Modifiers::VARARG) || params.iter().any(|p| p.is_vararg),
            kotlin && (params.iter().any(|p| p.has_default) || params.len() != parameters.len()),
        )
    });
    let most = parameters.len();
    arguments == most || variadic && arguments + 1 >= most || optional && arguments < most
}

/// Whether `ty` is a Java checked exception type (neither `RuntimeException`
/// nor `Error`).
fn is_checked_exception<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, ty: Type<'db>) -> bool {
    let TypeKind::Applied { base, .. } = ty.kind(db) else {
        return false;
    };
    let above = all_supertypes(db, view, *base);
    !std::iter::once(*base).chain(above).any(|class| {
        let fqn = class.fqn(db);
        fqn.class_path.len() == 1
            && matches!(fqn.package.as_str(), "java.lang" | "")
            && matches!(fqn.class_path[0].as_str(), "RuntimeException" | "Error")
    })
}

/// Whether the class of `sub` is that of `sup` or extends it.
fn extends<'db>(db: &'db dyn Db, view: ClassViewKey<'db>, sub: Type<'db>, sup: Type<'db>) -> bool {
    class_of(db, sub)
        .zip(class_of(db, sup))
        .is_some_and(|(sub, sup)| sub == sup || all_supertypes(db, view, sub).contains(&sup))
}

/// The item-tree function item of `member`, if it is a source method or
/// top-level function.
fn member_function_item(db: &dyn Db, member: MemberId<'_>) -> Option<FunctionItem> {
    if let Some(MemberItem::Method(f)) = body_member_item(db, member) {
        return Some(f);
    }
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let tree = vlie_item_tree::queries::item_tree(db, db.lookup_file(file)?);
    let index = member.index as usize;
    match vlie_declaration_index::class_item_for_fqn(tree, &member.owner.fqn(db)) {
        Some(class) => match class.members.get(index)? {
            MemberItem::Method(function) => Some(function.clone()),
            _ => None,
        },
        None => match tree.items.get(index)? {
            vlie_item_tree::Item::Function(function) => Some(function.clone()),
            _ => None,
        },
    }
}

/// The item-tree constructor item of `member`, if it is a source constructor.
fn member_constructor_item(db: &dyn Db, member: MemberId<'_>) -> Option<ConstructorItem> {
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let tree = vlie_item_tree::queries::item_tree(db, db.lookup_file(file)?);
    let class = vlie_declaration_index::class_item_for_fqn(tree, &member.owner.fqn(db))?;
    match class.members.get(member.index as usize)? {
        MemberItem::Constructor(ctor) => Some(ctor.clone()),
        _ => None,
    }
}

/// The import map of the file declaring `member`, falling back to `file`.
fn member_imports<'db>(
    db: &'db dyn Db,
    member: MemberId<'db>,
    file: SourceFile,
) -> Arc<FileImportMap<'db>> {
    let declaring = match member.owner.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Anonymous { file, .. }
        | DeclOrigin::Local { file, .. } => db.lookup_file(file),
        _ => None,
    };
    vlie_name_resolution::file_import_map(db, declaring.unwrap_or(file))
}

/// The types in the `throws` clause of `member`, which `file` declares or
/// calls.
fn declared_exceptions<'db>(
    db: &'db dyn Db,
    member: MemberId<'db>,
    file: SourceFile,
) -> Vec<Type<'db>> {
    let written: Vec<TypeRef> = member_function_item(db, member)
        .map(|item| item.throws.to_vec())
        .or_else(|| member_constructor_item(db, member).map(|item| item.throws.to_vec()))
        .or_else(|| {
            type_decl(db, symbol_view(db, file), member.owner)
                .member_throws(db, member.index)
                .map(|throws| throws.to_vec())
        })
        .unwrap_or_default();
    let imports = member_imports(db, member, file);
    written
        .iter()
        .filter_map(|ty| {
            vlie_inference_bodies::resolve_member_type_ref(
                db,
                &imports,
                member.owner,
                member.index,
                ty,
            )
        })
        .collect()
}

/// Whether the `throws` clause of the Java method `own` keeps it from
/// overriding or hiding `above` (JLS 8.4.8.3).
pub(super) fn throws_more<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    (own, written): (MemberId<'db>, usize),
    above: MemberId<'db>,
    file: SourceFile,
) -> bool {
    let thrown = declared_exceptions(db, own, file);
    let allowed = declared_exceptions(db, above, file);
    thrown.len() != written
        || thrown.into_iter().any(|ty| {
            class_of(db, ty).is_none()
                || is_checked_exception(db, view, ty)
                    && !allowed.iter().any(|&above| extends(db, view, ty, above))
        })
}
