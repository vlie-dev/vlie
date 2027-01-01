// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Visibility, static-import eligibility, and declaration-kind predicates for
//! name resolution candidates.

use vlie_item_tree::Visibility;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};

use crate::types::{ImportTarget, ResolvedName};

use super::kotlin_scopes;
use super::shared::is_visible;

/// Whether `candidate` may be brought into scope by a Java static import
/// (JLS 7.5.3, 7.5.4) or a Kotlin import of a Java class: a static field,
/// method, enum constant, or a static member type (interfaces, enums,
/// records, and annotation types are implicitly static per JLS 8.5.1 /
/// 9.1.1.3).
pub fn is_static_imported_member<'db>(
    db: &'db dyn Db,
    from: FileId,
    candidate: &ResolvedName<'db>,
) -> bool {
    match *candidate {
        ResolvedName::Member {
            owner,
            member_index,
        } => {
            let decl = vlie_declaration_index::type_decl_from(db, from, owner);
            let owner_is_interface = matches!(
                decl.kind(db),
                vlie_declaration_types::DeclKind::Interface
                    | vlie_declaration_types::DeclKind::FunInterface
                    | vlie_declaration_types::DeclKind::AnnotationDecl
            );
            decl.member(db, member_index).is_some_and(|m| match m.kind {
                vlie_declaration_types::MemberDeclKind::EnumConstant => true,
                // Interface fields are implicitly `public static final` (JLS 9.3).
                vlie_declaration_types::MemberDeclKind::Field { .. } if owner_is_interface => true,
                _ => m.modifiers.contains(vlie_item_tree::Modifiers::STATIC),
            })
        }
        ResolvedName::Type(tid) => {
            let decl = vlie_declaration_index::type_decl_from(db, from, tid);
            !decl.kind(db).is_class_like()
                || decl
                    .modifiers(db)
                    .contains(vlie_item_tree::Modifiers::STATIC)
        }
        _ => true,
    }
}

/// Whether a static import of a Java file in `package` binds the member
/// `candidate`: a static one that every class of the package can use (JLS
/// 7.5.3, 7.5.4). A private member is out of reach also for an import in the
/// file that declares it, and a protected one for an import in another
/// package, whatever its classes inherit (javac's `Check.importAccessible`).
pub(crate) fn is_java_static_importable<'db>(
    db: &'db dyn Db,
    from: FileId,
    package: &str,
    candidate: &ResolvedName<'db>,
) -> bool {
    match *candidate {
        ResolvedName::Member {
            owner,
            member_index,
        } => {
            let decl = vlie_declaration_index::type_decl_from(db, from, owner);
            let owner_is_interface = matches!(
                decl.kind(db),
                vlie_declaration_types::DeclKind::Interface
                    | vlie_declaration_types::DeclKind::FunInterface
                    | vlie_declaration_types::DeclKind::AnnotationDecl
            );
            decl.member(db, member_index).is_some_and(|member| {
                let is_static = match member.kind {
                    vlie_declaration_types::MemberDeclKind::EnumConstant => true,
                    vlie_declaration_types::MemberDeclKind::Field { .. } if owner_is_interface => {
                        true
                    }
                    _ => member.modifiers.contains(vlie_item_tree::Modifiers::STATIC),
                };
                is_static && java_import_reaches(db, owner, member.visibility, package)
            })
        }
        _ => is_static_imported_member(db, from, candidate),
    }
}

/// Whether a declaration with `visibility` in the package of `class` is
/// accessible in all of `package`.
pub fn java_import_reaches(
    db: &dyn Db,
    class: TypeId<'_>,
    visibility: Visibility,
    package: &str,
) -> bool {
    match visibility {
        Visibility::Private => false,
        Visibility::PackagePrivate | Visibility::Protected => {
            class.fqn(db).package.as_str() == package
        }
        Visibility::Public | Visibility::Internal => true,
    }
}

/// Whether `candidate` is an enum constant. Enum entries are static members of
/// their enum class and are not accessible through an extension receiver.
pub(super) fn is_enum_constant_member<'db>(
    db: &'db dyn Db,
    from: FileId,
    candidate: &ResolvedName<'db>,
) -> bool {
    let ResolvedName::Member {
        owner,
        member_index,
    } = *candidate
    else {
        return false;
    };
    vlie_declaration_index::type_decl_from(db, from, owner)
        .member(db, member_index)
        .is_some_and(|m| matches!(m.kind, vlie_declaration_types::MemberDeclKind::EnumConstant))
}

/// Whether `candidate` is a method member, so Java's single-static and
/// star-imported occurrences join into one overload set (JLS 15.12.1).
pub(super) fn is_method_member<'db>(
    db: &'db dyn Db,
    from: FileId,
    candidate: &ResolvedName<'db>,
) -> bool {
    let (ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    }) = *candidate
    else {
        return false;
    };
    vlie_declaration_index::type_decl_from(db, from, owner)
        .member(db, member_index)
        .is_some_and(|m| {
            matches!(
                m.kind,
                vlie_declaration_types::MemberDeclKind::Method { .. }
            )
        })
}

/// Whether `candidate` is visible from `from_file`/`from_package`, applying the
/// same [`is_visible`] rule used for enclosing-class members and qualified
/// paths. A Kotlin top-level function follows the same rule by its own
/// visibility, so a private one is visible only in its own file (REQ-2527).
/// Candidates that carry no declaration to check (locals, packages, `Error`)
/// are always visible. `enforce_visibility = false` keeps every candidate for
/// resolve-then-flag access diagnostics.
pub fn is_resolved_name_visible<'db>(
    db: &'db dyn Db,
    candidate: &ResolvedName<'db>,
    from_file: FileId,
    from_package: &str,
    enforce_visibility: bool,
) -> bool {
    if !enforce_visibility {
        return true;
    }
    match *candidate {
        ResolvedName::Type(type_id) => type_is_visible(db, type_id, from_file, from_package),
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => member_is_visible(db, owner, member_index, from_file, from_package),
        ResolvedName::ScriptProperty { file, .. } => {
            vlie_salsa::same_declaring_file(db, file, from_file)
        }
        // Kotlin has no package-private access.
        ResolvedName::TopLevelFn { file, item_index } => {
            vlie_salsa::same_declaring_file(db, file, from_file)
                || match top_level_fn_visibility(db, file, item_index) {
                    Some(Visibility::Private) => false,
                    Some(Visibility::Internal) => {
                        vlie_salsa::can_read_internal(db, from_file, file)
                    }
                    _ => true,
                }
        }
        ResolvedName::Local(_)
        | ResolvedName::Captured { .. }
        | ResolvedName::Package(_)
        | ResolvedName::Error => true,
    }
}

/// The declared visibility of the Kotlin top-level function at `item_index`
/// of `file`, or `None` when no function sits there.
fn top_level_fn_visibility(
    db: &dyn Db,
    file: FileId,
    item_index: u32,
) -> Option<vlie_item_tree::Visibility> {
    let source = db.lookup_file(file)?;
    match vlie_item_tree::queries::item_tree(db, source)
        .items
        .get(item_index as usize)?
    {
        vlie_item_tree::Item::Function(f) => Some(f.visibility),
        _ => None,
    }
}

/// Whether a declaration with `visibility`, in `owner`'s package, is visible
/// from `from_file`/`from_package`, by where `owner` was declared.
///
/// A source declaration follows [`is_visible`]. A classpath declaration
/// follows the same rule as `javac` reads it from its class file (REQ-9771):
/// `private` is never visible to source, `package-private` only to the same
/// package name, and `internal` only to friend archives. Anything else (an
/// anonymous or error type) has no access to enforce.
pub fn visible_by_origin<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    visibility: vlie_item_tree::Visibility,
    from_file: FileId,
    from_package: &str,
) -> bool {
    let package = owner.fqn(db).package;
    match owner.origin(db) {
        DeclOrigin::Source(owner_file) => is_visible(
            db,
            visibility,
            owner_file,
            &package,
            from_file,
            from_package,
        ),
        DeclOrigin::Bytecode => match visibility {
            Visibility::Private => false,
            Visibility::PackagePrivate => package.as_str() == from_package,
            Visibility::Internal => vlie_declaration_index::is_friend_archive(
                db,
                vlie_declaration_index::ClassViewKey::of_file(db, from_file),
                owner,
            ),
            Visibility::Public | Visibility::Protected => true,
        },
        _ => true,
    }
}

/// Whether the type declaration itself (not a member of it) is visible from
/// `from_file`/`from_package`.
pub fn type_is_visible<'db>(
    db: &'db dyn Db,
    type_id: TypeId<'db>,
    from_file: FileId,
    from_package: &str,
) -> bool {
    let visibility = vlie_declaration_index::type_decl_from(db, from_file, type_id).visibility(db);
    visible_by_origin(db, type_id, visibility, from_file, from_package)
}

/// Whether the member with `member_index` on `owner` is visible from
/// `from_file`/`from_package`. A member the owner does not declare has nothing
/// to enforce.
pub(super) fn member_is_visible<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    member_index: u32,
    from_file: FileId,
    from_package: &str,
) -> bool {
    let Some(member) =
        vlie_declaration_index::type_decl_from(db, from_file, owner).member(db, member_index)
    else {
        return true;
    };
    visible_by_origin(db, owner, member.visibility, from_file, from_package)
}

/// The declaration an import brings in, expanding a typealias to the class it
/// stands for.
pub fn import_target_to_resolved<'db>(
    db: &'db dyn Db,
    from: FileId,
    target: &ImportTarget<'db>,
) -> Option<ResolvedName<'db>> {
    match target {
        ImportTarget::TypeAlias(alias) => {
            kotlin_scopes::aliased_class(db, from, *alias).map(ResolvedName::Type)
        }
        ImportTarget::Type(t) => Some(ResolvedName::Type(*t)),
        ImportTarget::Member {
            owner,
            member_index,
        } => Some(ResolvedName::Member {
            owner: *owner,
            member_index: *member_index,
        }),
        ImportTarget::Unresolved => None,
    }
}

pub(super) fn decl_source_file<'db>(db: &'db dyn Db, type_id: TypeId<'db>) -> Option<FileId> {
    match type_id.origin(db) {
        DeclOrigin::Source(file) => Some(file),
        _ => None,
    }
}
