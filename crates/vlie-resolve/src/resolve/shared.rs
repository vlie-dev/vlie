// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_def::{PackageName, Visibility};
use vlie_salsa::FileId;

use crate::types::{Namespace, ResolvedName};

/// Whether `visibility` permits access from `from_file`/`from_package` to a
/// declaration in `decl_file`/`decl_package`.
///
/// Subclass checks for protected access belong to inference.
pub fn is_visible(
    db: &dyn vlie_salsa::Db,
    visibility: Visibility,
    decl_file: FileId,
    decl_package: &str,
    from_file: FileId,
    from_package: &str,
) -> bool {
    match visibility {
        Visibility::Public => true,
        Visibility::Protected => true,
        Visibility::Internal => vlie_salsa::can_read_internal(db, from_file, decl_file),
        Visibility::PackagePrivate => decl_package == from_package,
        Visibility::Private => vlie_salsa::same_declaring_file(db, decl_file, from_file),
    }
}

pub(super) fn filter_ns<'db>(
    candidates: SmallVec<[ResolvedName<'db>; 1]>,
    ns: Namespace,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    if ns == Namespace::Both {
        return candidates;
    }
    candidates
        .into_iter()
        .filter(|c| matches_namespace(c, ns))
        .collect()
}

/// Keep only the candidates that can be *invoked* — JLS §6.5.7.1's method
/// namespace. A member is callable when its declaration is a method or
/// constructor; a field, property or enum constant is not. A local is never
/// callable in Java, and in Kotlin a lambda-typed local is reached through the
/// caller's own fallback rather than here.
pub(super) fn filter_callable<'db>(
    db: &'db dyn vlie_salsa::Db,
    from: vlie_salsa::FileId,
    candidates: SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    candidates
        .into_iter()
        .filter(|c| match c {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => match owner.origin(db) {
                // A local or anonymous class has no declaration in the
                // declaration index; its members are read from its body.
                vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. } => {
                    vlie_hir::local_or_anon_member_method(db, *owner, *member_index).is_some()
                }
                // Keyed on the carried `member_index`, not the position in
                // the list: a `MemberDecl` list skips the members that
                // declare no callable or value (a nested type, a type
                // alias), so position and `member_index` diverge as soon as
                // a class interleaves one.
                _ => vlie_def::type_decl_from(db, from, *owner)
                    .member(db, *member_index)
                    .is_some_and(|m| {
                        matches!(
                            m.kind,
                            vlie_def::MemberDeclKind::Method { .. }
                                | vlie_def::MemberDeclKind::Constructor { .. }
                        )
                    }),
            },
            ResolvedName::TopLevelFn { .. } | ResolvedName::Error => true,
            ResolvedName::Local(_)
            | ResolvedName::ScriptProperty { .. }
            | ResolvedName::Captured { .. }
            | ResolvedName::Type(_)
            | ResolvedName::Package(_) => false,
        })
        .collect()
}

/// Whether the source function `candidate` declares a receiver, as a Kotlin
/// extension does. A call on a receiver can't mean one that declares none.
/// `None` when `candidate` is no function a source file declares, as `view`
/// reads its declarations.
pub fn declares_receiver<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<bool> {
    let (file, member) = match *candidate {
        ResolvedName::TopLevelFn { file, item_index } => (file, Err(item_index)),
        ResolvedName::Member {
            owner,
            member_index,
        } => match owner.origin(db) {
            vlie_salsa::DeclOrigin::Source(file) => (file, Ok((owner, member_index))),
            _ => return None,
        },
        _ => return None,
    };
    let tree = vlie_def::declarations_in(db, view, db.lookup_file(file)?);
    let function = match member {
        Err(index) => match tree.items.get(index as usize)? {
            vlie_def::Item::Function(function) => function,
            _ => return None,
        },
        Ok((owner, index)) => match vlie_def::class_item_for_fqn(tree, &owner.fqn(db))?
            .members
            .get(index as usize)?
        {
            vlie_def::MemberItem::Method(function) => function,
            _ => return None,
        },
    };
    Some(function.receiver_type.is_some())
}

/// Whether a Kotlin call on a receiver can mean `candidate`: not a source
/// function that declares no receiver, and not a source property unless its
/// written type may be a function type with a receiver. A property with no
/// written type counts as one of another type.
pub fn may_take_receiver<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    candidate: &ResolvedName<'db>,
) -> bool {
    if let Some(declared) = declares_receiver(db, view, candidate) {
        return declared;
    }
    let ResolvedName::Member {
        owner,
        member_index,
    } = *candidate
    else {
        return true;
    };
    let vlie_salsa::DeclOrigin::Source(file) = owner.origin(db) else {
        return true;
    };
    let Some(file) = db.lookup_file(file) else {
        return true;
    };
    let tree = vlie_def::declarations_in(db, view, file);
    let Some(vlie_def::MemberItem::Property(property)) =
        vlie_def::class_item_for_fqn(tree, &owner.fqn(db))
            .and_then(|class| class.members.get(member_index as usize))
    else {
        return true;
    };
    match &property.type_ref {
        // A class type has no function type's receiver. An alias or a type
        // that doesn't resolve may have.
        Some(written @ vlie_def::TypeRef::Named { .. }) => {
            let imports = crate::import_map::file_import_map(db, file);
            crate::resolve_type_ref_to_id(db, &imports, written).is_none()
        }
        Some(written) => matches!(written, vlie_def::TypeRef::Function { .. }),
        None => false,
    }
}

/// Drop the source members that a Kotlin call on a receiver can't mean, so
/// they don't end its walk outward.
pub(super) fn filter_receiver_takers<'db>(
    db: &'db dyn vlie_salsa::Db,
    from: vlie_salsa::FileId,
    mut candidates: SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    let view = vlie_def::ClassViewKey::of_file(db, from);
    candidates.retain(|candidate| may_take_receiver(db, view, candidate));
    candidates
}

/// Drop the candidates that are methods: in Java a simple expression name, or
/// the first identifier of an ambiguous name, never names a method (JLS
/// 6.5.2, 6.5.6.1), so a method neither matches nor ends the walk outward to a
/// field or a captured local of the same name.
pub(super) fn filter_variables<'db>(
    db: &'db dyn vlie_salsa::Db,
    from: vlie_salsa::FileId,
    candidates: SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    candidates
        .into_iter()
        .filter(|c| match c {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => match owner.origin(db) {
                // A local or anonymous class's members are read from its
                // body, as `filter_callable` reads them.
                vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. } => {
                    vlie_hir::local_or_anon_member_method(db, *owner, *member_index).is_none()
                }
                _ => !vlie_def::type_decl_from(db, from, *owner)
                    .member(db, *member_index)
                    .is_some_and(|m| {
                        matches!(
                            m.kind,
                            vlie_def::MemberDeclKind::Method { .. }
                                | vlie_def::MemberDeclKind::Constructor { .. }
                        )
                    }),
            },
            _ => true,
        })
        .collect()
}

fn matches_namespace(candidate: &ResolvedName<'_>, ns: Namespace) -> bool {
    match candidate {
        ResolvedName::Local(_)
        | ResolvedName::Captured { .. }
        | ResolvedName::Member { .. }
        | ResolvedName::Extension { .. }
        | ResolvedName::ScriptProperty { .. }
        | ResolvedName::TopLevelFn { .. } => ns == Namespace::Value,
        ResolvedName::Type(_) | ResolvedName::Package(_) => ns == Namespace::Type,
        ResolvedName::Error => true,
    }
}

pub(super) fn join_package(pkg: &PackageName) -> SmolStr {
    pkg.segments()
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(".")
        .into()
}

pub(super) fn package_to_string(pkg: &Option<PackageName>) -> SmolStr {
    pkg.as_ref().map(join_package).unwrap_or_default()
}
