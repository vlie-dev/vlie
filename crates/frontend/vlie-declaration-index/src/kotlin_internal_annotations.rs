// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Recognition of `@kotlin.internal.*` annotations (`LowPriorityInOverloadResolution`,
//! `OnlyInputTypes`) resolved in source import scope or by qualified bytecode name.

use vlie_core::FileId;
use vlie_salsa::Db;

use vlie_item_tree::{Annotation, ImportItem, Name};

fn dotted(path: &[Name]) -> String {
    path.iter().map(Name::as_str).collect::<Vec<_>>().join(".")
}

fn annotation_is_kotlin(
    db: &dyn Db,
    source: Option<FileId>,
    annotation: &Annotation,
    class: &str,
    target_pkg: &[&str],
    default_imported: bool,
) -> bool {
    let matches_pkg = |path: &[Name]| {
        path.len() == target_pkg.len()
            && path
                .iter()
                .zip(target_pkg.iter())
                .all(|(seg, expected)| seg.as_str() == *expected)
    };
    if let Some(qualifier) = &annotation.qualifier {
        return annotation.name.as_str() == class && matches_pkg(qualifier);
    }
    let Some(file_ref) = source.and_then(|id| db.lookup_file(id)) else {
        return false;
    };
    if !file_ref.language(db).is_kotlin() {
        return false;
    }
    let header = vlie_item_tree::queries::file_header(db, file_ref);
    let simple = annotation.name.as_str();
    for import in header.imports.iter() {
        if let ImportItem::Named { path, alias } = import
            && alias
                .as_ref()
                .or_else(|| path.last())
                .is_some_and(|n| n.as_str() == simple)
        {
            return path.len() == target_pkg.len() + 1
                && matches_pkg(&path[..target_pkg.len()])
                && path[target_pkg.len()].as_str() == class;
        }
    }
    // An alias import takes the class's own name out of its package and of
    // every star import of it.
    let renamed = |pkg: &str| {
        header.imports.iter().any(|import| match import {
            ImportItem::Named {
                path,
                alias: Some(_),
            } => path
                .split_last()
                .is_some_and(|(name, parent)| name.as_str() == simple && dotted(parent) == pkg),
            _ => false,
        })
    };
    let target = target_pkg.join(".");
    if simple != class || renamed(&target) {
        return false;
    }
    let current_pkg = header
        .package
        .as_ref()
        .map(|p| dotted(p.segments()))
        .unwrap_or_default();
    if current_pkg == target {
        return true;
    }
    let file_id = file_ref.file_id(db);
    let scoped = crate::ScopedTypeIndex::new(db, file_id);
    let has_type = |pkg: &str| {
        !renamed(pkg)
            && (!scoped.lookup(pkg, simple).is_empty()
                || crate::classpath_type_id_from(db, file_id, pkg, simple).is_some())
    };
    if has_type(&current_pkg) {
        return false;
    }
    let mut star_imported = false;
    for import in header.imports.iter() {
        if let ImportItem::Star { path } = import {
            if matches_pkg(path) {
                star_imported = true;
            } else if has_type(&dotted(path)) {
                return false;
            }
        }
    }
    star_imported || default_imported
}

/// Whether `annotations` carry `@kotlin.internal.LowPriorityInOverloadResolution`,
/// resolved in `source`'s imports/aliases (or by qualified name in bytecode).
pub fn has_low_priority_in_overload_resolution(
    db: &dyn Db,
    source: Option<FileId>,
    annotations: &[Annotation],
) -> bool {
    annotations.iter().any(|a| {
        annotation_is_kotlin(
            db,
            source,
            a,
            "LowPriorityInOverloadResolution",
            &["kotlin", "internal"],
            false,
        )
    })
}

/// Whether `annotations` carry `@kotlin.internal.OnlyInputTypes`, resolved in
/// `source`'s imports/aliases (or by qualified name in bytecode).
pub fn has_only_input_types(
    db: &dyn Db,
    source: Option<FileId>,
    annotations: &[Annotation],
) -> bool {
    annotations.iter().any(|a| {
        annotation_is_kotlin(
            db,
            source,
            a,
            "OnlyInputTypes",
            &["kotlin", "internal"],
            false,
        )
    })
}

/// Whether the Kotlin declaration opts into lambda-result overload resolution.
pub fn has_overload_resolution_by_lambda_return_type(
    db: &dyn Db,
    source: Option<FileId>,
    annotations: &[Annotation],
) -> bool {
    annotations.iter().any(|a| {
        annotation_is_kotlin(
            db,
            source,
            a,
            "OverloadResolutionByLambdaReturnType",
            &["kotlin"],
            true,
        )
    })
}
