// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Recognition of `@kotlin.internal.*` annotations (`LowPriorityInOverloadResolution`,
//! `OnlyInputTypes`) resolved in source import scope or by qualified bytecode name.

use vlie_core::FileId;
use vlie_salsa::Db;

use vlie_item_tree::{Annotation, ImportItem, Name};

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
    if simple != class {
        return false;
    }
    let current_pkg = header
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(Name::as_str)
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();
    if current_pkg == target_pkg.join(".") {
        return true;
    }
    let file_id = file_ref.file_id(db);
    let scoped = crate::ScopedTypeIndex::new(db, file_id);
    let has_type = |pkg: &str| {
        !scoped.lookup(pkg, simple).is_empty()
            || crate::classpath_type_id_from(db, file_id, pkg, simple).is_some()
    };
    if has_type(&current_pkg) {
        return false;
    }
    let mut star_imported = false;
    for import in header.imports.iter() {
        if let ImportItem::Star { path } = import {
            if matches_pkg(path) {
                star_imported = true;
            } else if has_type(&path.iter().map(Name::as_str).collect::<Vec<_>>().join(".")) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_overload_annotations_resolve_identity_with_imports_and_aliases() {
        let (db_user, file_user) = vlie_salsa::TestDb::single_kotlin(
            r#"
            annotation class LowPriorityInOverloadResolution
            annotation class OnlyInputTypes
            @LowPriorityInOverloadResolution
            fun <@OnlyInputTypes T> userAnnotated(x: T): T = x
        "#,
        );
        let db_u = db_user.db();
        let tree_u = vlie_item_tree::queries::item_tree(db_u, file_user);
        let f_u = tree_u
            .items
            .iter()
            .find_map(|i| match i {
                vlie_item_tree::Item::Function(f) => Some(f),
                _ => None,
            })
            .expect("function");
        assert!(!has_low_priority_in_overload_resolution(
            db_u,
            Some(file_user.file_id(db_u)),
            &f_u.annotations
        ));
        assert!(!has_only_input_types(
            db_u,
            Some(file_user.file_id(db_u)),
            &f_u.type_params[0].annotations
        ));

        let (db_real, file_real) = vlie_salsa::TestDb::single_kotlin(
            r#"
            import kotlin.internal.LowPriorityInOverloadResolution as LowPrio
            import kotlin.internal.OnlyInputTypes
            @LowPrio
            fun <@OnlyInputTypes T> internalAnnotated(x: T): T = x
        "#,
        );
        let db_r = db_real.db();
        let tree_r = vlie_item_tree::queries::item_tree(db_r, file_real);
        let f_r = tree_r
            .items
            .iter()
            .find_map(|i| match i {
                vlie_item_tree::Item::Function(f) => Some(f),
                _ => None,
            })
            .expect("function");
        assert!(has_low_priority_in_overload_resolution(
            db_r,
            Some(file_real.file_id(db_r)),
            &f_r.annotations
        ));
        assert!(has_only_input_types(
            db_r,
            Some(file_real.file_id(db_r)),
            &f_r.type_params[0].annotations
        ));
    }
}
