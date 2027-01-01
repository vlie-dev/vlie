// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The files a search reads for a symbol, as its visibility allows
//! (REQ-1335).

use vlie_core::FileId;
use vlie_hir_queries::DefKind;
use vlie_item_tree::Visibility;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_syntax_kind::SyntaxKind;

use crate::navigation::{
    declared_here, def_target, file_package, header_name, is_type_declaration,
};

/// The files that can name `symbol`, as its visibility allows (REQ-1335).
/// Its declaring file is always one, first, because a file outside the
/// workspace, as an editor opens without a workspace root, still names its
/// own declarations, and a rename that missed those uses would be partial
/// (REQ-6047).
pub fn candidate_files<'db>(db: &'db dyn Db, symbol: &DefKind<'db>) -> Vec<FileId> {
    // A parameter is named by the labels of the calls of its function, so
    // it is searched wherever that function is visible, and a property a
    // constructor declares wherever its class is, even when private.
    let callee = parameter_owner(db, symbol);
    let mut files = visible_files(db, callee.as_ref().unwrap_or(symbol));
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
        DefKind::TypeAlias(loc) => {
            vlie_declarations_kotlin::source_alias_item(db, *loc).map(|(file, _)| file)
        }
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
        DefKind::TypeAlias(loc) => {
            if let Some((file, alias)) = vlie_declarations_kotlin::source_alias_item(db, *loc) {
                let mut visibility = alias.visibility;
                if let vlie_declaration_index::TypeAliasLoc::Member { owner, .. } = loc {
                    visibility = narrower(visibility, enclosing_visibility(db, *owner));
                }
                return files_for_visibility(db, file, visibility);
            }
            None
        }
        DefKind::Type(tid) => source_file(&tid.origin(db)).map(|f| (f, *tid, None)),
        DefKind::Function(member)
        | DefKind::Field(member)
        | DefKind::Property(member)
        | DefKind::Constructor(member) => {
            source_file(&member.owner.origin(db)).map(|f| (f, member.owner, Some(member.index)))
        }
        _ => None,
    };
    let Some((file, owner, member)) = declaring else {
        return all_workspace_files(db);
    };
    // Body-local class declarations can only be named in their own file.
    // An override's named ancestors still contribute their wider scopes.
    if matches!(
        owner.origin(db),
        DeclOrigin::Anonymous { .. } | DeclOrigin::Local { .. }
    ) {
        return vec![file];
    }
    let decl = vlie_declaration_index::type_decl(db, owner);
    let class_visibility = enclosing_visibility(db, owner);
    let visibility = match member {
        None => class_visibility,
        Some(index) => {
            let Some(found) = decl.member(db, index) else {
                return all_workspace_files(db);
            };
            // A member is no more visible than its class.
            narrower(found.visibility, class_visibility)
        }
    };
    files_for_visibility(db, file, visibility)
}

fn all_workspace_files(db: &dyn Db) -> Vec<FileId> {
    db.workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default()
}

fn files_for_visibility(db: &dyn Db, file: FileId, visibility: Visibility) -> Vec<FileId> {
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
            all_workspace_files(db)
                .into_iter()
                .enumerate()
                .filter_map(|(i, f)| {
                    if i.is_multiple_of(256) {
                        db.unwind_if_revision_cancelled();
                    }
                    db.lookup_file(f)
                        .is_some_and(|s| file_package(db, s) == package)
                        .then_some(f)
                })
                .collect()
        }
        Visibility::Internal => all_workspace_files(db)
            .into_iter()
            .enumerate()
            .filter_map(|(i, from)| {
                if i.is_multiple_of(256) {
                    db.unwind_if_revision_cancelled();
                }
                (vlie_salsa::can_read_internal(db, from, file)
                    || db
                        .module_assignments()
                        .is_none_or(|modules| modules.module_of(db, from).is_none()))
                .then_some(from)
            })
            .collect(),
        Visibility::Protected | Visibility::Public => all_workspace_files(db),
    }
}

/// The visibility of the class `owner` as code outside it sees it: its own,
/// narrowed by every class it is nested in, because a public member type of
/// a private class is no more visible than that class (REQ-1335).
fn enclosing_visibility(db: &dyn Db, owner: TypeId<'_>) -> Visibility {
    let fqn = owner.fqn(db);
    let mut visibility = vlie_declaration_index::type_decl(db, owner).visibility(db);
    for depth in 1..fqn.class_path.len() {
        let outer = vlie_salsa::FqName::new(fqn.package.clone(), fqn.class_path[..depth].into());
        let outer = TypeId::new(db, owner.origin(db), outer);
        visibility = narrower(
            visibility,
            vlie_declaration_index::type_decl(db, outer).visibility(db),
        );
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

/// The function, or for a constructor the class, whose parameter `symbol`
/// is, a local or a constructor's property, when a Kotlin declaration that
/// other code can name.
fn parameter_owner<'db>(db: &'db dyn Db, symbol: &DefKind<'db>) -> Option<DefKind<'db>> {
    let file = match symbol {
        DefKind::Local { body_owner, .. } => body_owner.file(db),
        DefKind::Property(member) => source_file(&member.owner.origin(db))?,
        _ => return None,
    };
    let source = db.lookup_file(file)?;
    if !source.language(db).is_kotlin() {
        return None;
    }
    let target = def_target(db, symbol)?;
    let root = vlie_parse_queries::queries::full_cst(db, source).cst();
    let parameter =
        vlie_parse_queries::positioning::token_at_offset(&root, target.focus_range.start())
            .right_biased()?
            .parent_ancestors()
            .find(|n| matches!(n.kind(), SyntaxKind::KT_PARAM | SyntaxKind::KT_CLASS_PARAM))?;
    let list = parameter.parent().filter(|n| {
        matches!(
            n.kind(),
            SyntaxKind::KT_PARAM_LIST | SyntaxKind::KT_CLASS_PARAM_LIST
        )
    })?;
    if let DefKind::Property(member) = symbol {
        return (parameter.kind() == SyntaxKind::KT_CLASS_PARAM)
            .then_some(DefKind::Type(member.owner));
    }
    let declaration = list.parent()?;
    let declaration = match declaration.kind() {
        SyntaxKind::KT_FUN_DECL => declaration,
        SyntaxKind::KT_PRIMARY_CONSTRUCTOR | SyntaxKind::KT_SECONDARY_CONSTRUCTOR => declaration
            .ancestors()
            .find(|n| is_type_declaration(n.kind()))?,
        kind if is_type_declaration(kind) => declaration,
        _ => return None,
    };
    declared_here(db, source, &header_name(&declaration)?)
}
