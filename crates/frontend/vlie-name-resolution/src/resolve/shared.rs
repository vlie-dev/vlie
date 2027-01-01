// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_item_tree::{PackageName, Visibility};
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

/// Whether `name` is a Kotlin property with an extension receiver, top-level
/// or a class's member.
pub fn is_extension_property<'db>(
    db: &'db dyn vlie_salsa::Db,
    from: vlie_salsa::FileId,
    name: &ResolvedName<'db>,
) -> bool {
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *name
    else {
        return false;
    };
    if let Some(members) = vlie_hir_queries::local_or_anon_members(db, owner) {
        return matches!(members.get(member_index as usize), Some(vlie_item_tree::MemberItem::Property(p)) if p.receiver_type.is_some());
    }
    vlie_declaration_index::type_decl_from(db, from, owner)
        .member(db, member_index)
        .is_some_and(|member| {
            matches!(
                member.kind,
                vlie_declaration_types::MemberDeclKind::Property {
                    receiver_type_index: Some(_),
                    ..
                }
            )
        })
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
                    vlie_hir_queries::local_or_anon_member_method(db, *owner, *member_index)
                        .is_some()
                }
                // Keyed on the carried `member_index`, not the position in
                // the list: a `MemberDecl` list skips the members that
                // declare no callable or value (a nested type, a type
                // alias), so position and `member_index` diverge as soon as
                // a class interleaves one.
                _ => vlie_declaration_index::type_decl_from(db, from, *owner)
                    .member(db, *member_index)
                    .is_some_and(|m| {
                        matches!(
                            m.kind,
                            vlie_declaration_types::MemberDeclKind::Method { .. }
                                | vlie_declaration_types::MemberDeclKind::Constructor { .. }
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

/// The candidates a Kotlin name read with no call can mean among
/// `candidates`: no member function and no top-level one.
pub fn without_functions<'db>(
    db: &'db dyn vlie_salsa::Db,
    from: vlie_salsa::FileId,
    mut candidates: SmallVec<[ResolvedName<'db>; 1]>,
) -> SmallVec<[ResolvedName<'db>; 1]> {
    candidates.retain(|candidate| !matches!(candidate, ResolvedName::TopLevelFn { .. }));
    filter_variables(db, from, candidates)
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
                    vlie_hir_queries::local_or_anon_member_method(db, *owner, *member_index)
                        .is_none()
                }
                _ => !vlie_declaration_index::type_decl_from(db, from, *owner)
                    .member(db, *member_index)
                    .is_some_and(|m| {
                        matches!(
                            m.kind,
                            vlie_declaration_types::MemberDeclKind::Method { .. }
                                | vlie_declaration_types::MemberDeclKind::Constructor { .. }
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

pub fn join_package(pkg: &PackageName) -> SmolStr {
    let segs = pkg.segments();
    if segs.is_empty() {
        return SmolStr::default();
    }
    if let [only] = segs {
        return SmolStr::new(only.as_str());
    }
    let len = segs.iter().map(|s| s.as_str().len()).sum::<usize>() + segs.len() - 1;
    let mut joined = String::with_capacity(len);
    for (i, seg) in segs.iter().enumerate() {
        if i > 0 {
            joined.push('.');
        }
        joined.push_str(seg.as_str());
    }
    SmolStr::new(joined)
}

pub fn package_to_string(pkg: &Option<PackageName>) -> SmolStr {
    pkg.as_ref().map(join_package).unwrap_or_default()
}
