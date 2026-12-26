// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The files a search reads for a symbol, as its visibility allows
//! (REQ-1335).

use vlie_common::FileId;
use vlie_def::Visibility;
use vlie_hir::DefKind;
use vlie_salsa::{Db, DeclOrigin, TypeId};

use crate::navigation::file_package;

/// The files that can name `symbol`, as its visibility allows (REQ-1335).
/// Its declaring file is always one, first, because a file outside the
/// workspace, as an editor opens without a workspace root, still names its
/// own declarations, and a rename that missed those uses would be partial
/// (REQ-6047).
pub(super) fn candidate_files(db: &dyn Db, symbol: &DefKind<'_>) -> Vec<FileId> {
    let mut files = visible_files(db, symbol);
    if let Some(declaring) = declaring_file(db, symbol)
        && !files.contains(&declaring)
    {
        files.insert(0, declaring);
    }
    files
}

/// The source file that declares `symbol`, if source declares it.
fn declaring_file(db: &dyn Db, symbol: &DefKind<'_>) -> Option<FileId> {
    match symbol {
        DefKind::Local { body_owner, .. } => Some(body_owner.file(db)),
        DefKind::Type(tid) => source_file(&tid.origin(db)),
        DefKind::TypeAlias(loc) => vlie_def::source_alias_item(db, *loc).map(|(file, _)| file),
        DefKind::Function(member)
        | DefKind::Field(member)
        | DefKind::Property(member)
        | DefKind::Constructor(member) => source_file(&member.owner.origin(db)),
        _ => None,
    }
}

/// The workspace files `symbol`'s visibility lets name it.
fn visible_files(db: &dyn Db, symbol: &DefKind<'_>) -> Vec<FileId> {
    let declaring = match symbol {
        DefKind::Local { body_owner, .. } => return vec![body_owner.file(db)],
        DefKind::Type(tid) => source_file(&tid.origin(db)).map(|f| (f, *tid, None)),
        DefKind::Function(member)
        | DefKind::Field(member)
        | DefKind::Property(member)
        | DefKind::Constructor(member) => {
            source_file(&member.owner.origin(db)).map(|f| (f, member.owner, Some(member.index)))
        }
        _ => None,
    };
    let all = || {
        db.workspace()
            .map(|w| w.files(db).to_vec())
            .unwrap_or_default()
    };
    let Some((file, owner, member)) = declaring else {
        return all();
    };
    // Body-local class declarations can only be named in their own file.
    // An override's named ancestors still contribute their wider scopes.
    if matches!(
        owner.origin(db),
        DeclOrigin::Anonymous { .. } | DeclOrigin::Local { .. }
    ) {
        return vec![file];
    }
    let decl = vlie_def::type_decl(db, owner);
    let class_visibility = enclosing_visibility(db, owner);
    let visibility = match member {
        None => class_visibility,
        Some(index) => {
            let Some(found) = decl.member(db, index) else {
                return all();
            };
            // A member is no more visible than its class.
            narrower(found.visibility, class_visibility)
        }
    };
    match visibility {
        Visibility::Private => {
            // A private member is visible in the whole top-level class,
            // which its declaring file holds.
            vec![file]
        }
        Visibility::PackagePrivate => {
            let package = db
                .lookup_file(file)
                .map(|f| file_package(db, f))
                .unwrap_or_default();
            all()
                .into_iter()
                .filter(|&f| {
                    db.lookup_file(f)
                        .is_some_and(|s| file_package(db, s) == package)
                })
                .collect()
        }
        Visibility::Internal => all()
            .into_iter()
            .filter(|&from| {
                vlie_salsa::can_read_internal(db, from, file)
                    || db
                        .module_assignments()
                        .is_none_or(|modules| modules.module_of(db, from).is_none())
            })
            .collect(),
        Visibility::Protected | Visibility::Public => all(),
    }
}

/// The visibility of the class `owner` as code outside it sees it: its own,
/// narrowed by every class it is nested in, because a public member type of
/// a private class is no more visible than that class (REQ-1335).
fn enclosing_visibility(db: &dyn Db, owner: TypeId<'_>) -> Visibility {
    let fqn = owner.fqn(db);
    let mut visibility = vlie_def::type_decl(db, owner).visibility(db);
    for depth in 1..fqn.class_path.len() {
        let outer = vlie_salsa::FqName::new(fqn.package.clone(), fqn.class_path[..depth].into());
        let outer = TypeId::new(db, owner.origin(db), outer);
        visibility = narrower(visibility, vlie_def::type_decl(db, outer).visibility(db));
    }
    visibility
}

fn narrower(a: Visibility, b: Visibility) -> Visibility {
    let rank = |v: Visibility| match v {
        Visibility::Private => 0,
        Visibility::PackagePrivate => 1,
        Visibility::Internal => 2,
        Visibility::Protected => 3,
        Visibility::Public => 4,
    };
    if rank(a) <= rank(b) { a } else { b }
}

fn source_file(origin: &DeclOrigin) -> Option<FileId> {
    match origin {
        DeclOrigin::Source(file)
        | DeclOrigin::Anonymous { file, .. }
        | DeclOrigin::Local { file, .. } => Some(*file),
        _ => None,
    }
}
