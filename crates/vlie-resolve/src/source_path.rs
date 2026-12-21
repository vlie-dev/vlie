// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What javac finds on a compilation's source path when it looks a class up
//! by name (ADR-0570).
//!
//! javac reads a class `p.C` from the source path as the file `p/C.java`
//! under one of its entries, and a package `p` exists once a directory `p`
//! of an entry lists a file. A source path file that declares no class `p.C`
//! is what javac reports as `cant.access` with `bad.source.file.header`.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_salsa::{Db, FileId};

use crate::import_map::FileImportMap;
use crate::types::StarImportSource;

/// Each source path file by its logical path.
#[salsa::tracked(returns(clone))]
fn source_path_files_by_path(db: &dyn Db) -> Arc<FxHashMap<SmolStr, FileId>> {
    let Some(paths) = db.source_paths() else {
        return Arc::default();
    };
    Arc::new(
        paths
            .files(db)
            .iter()
            .filter_map(|&id| Some((db.lookup_file(id)?.path(db).clone(), id)))
            .collect(),
    )
}

/// `entry/relative`, or `relative` for the empty entry the gold harness and
/// a relative root can name.
fn under(entry: &str, relative: &str) -> String {
    if entry.is_empty() {
        relative.to_string()
    } else {
        format!("{entry}/{relative}")
    }
}

/// The source path file javac reads when `file` looks up the class whose
/// binary name is `fqn`, when that file declares no top-level class `fqn`:
/// the file's name, such as `A.java`. `None` when no entry of `file`'s
/// source path holds the file, or the file declares the class.
pub fn file_without_class(db: &dyn Db, file: FileId, fqn: &str) -> Option<SmolStr> {
    let entries = db.source_paths()?.entries_of(db, file)?;
    let by_path = source_path_files_by_path(db);
    let relative = format!("{}.java", fqn.replace('.', "/"));
    let (package, simple) = fqn.rsplit_once('.').unwrap_or(("", fqn));
    let found = entries
        .iter()
        .find_map(|entry| by_path.get(under(entry, &relative).as_str()).copied())?;
    let source = db.lookup_file(found)?;
    let tree = vlie_def::queries::item_tree(db, source);
    let declared_package = tree
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();
    let declares = declared_package == package
        && tree.items.iter().any(|item| match item {
            vlie_def::Item::Class(class) => {
                class.name.as_ref().is_some_and(|n| n.as_str() == simple)
            }
            _ => false,
        });
    if declares {
        return None;
    }
    Some(SmolStr::new(
        relative.rsplit('/').next().unwrap_or(&relative),
    ))
}

/// The class a simple type name `name` that resolves to nothing names, when
/// javac would read it from a source path file that doesn't declare it: the
/// same package's `p.name`, then each type-import-on-demand's, in javac's
/// order of lookup (JLS 6.4.1). Returns the binary name and the file's name.
pub fn simple_name_without_class(
    db: &dyn Db,
    file: FileId,
    import_map: &FileImportMap<'_>,
    name: &str,
) -> Option<(SmolStr, SmolStr)> {
    db.source_paths()?.entries_of(db, file)?;
    let package = import_map
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default();
    let qualify = |package: &str| {
        if package.is_empty() {
            SmolStr::new(name)
        } else {
            SmolStr::new(format!("{package}.{name}"))
        }
    };
    let on_demand = import_map
        .on_demand
        .iter()
        .filter_map(|star| match &star.source {
            StarImportSource::Package(p) => Some(qualify(
                &p.segments()
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join("."),
            )),
            _ => None,
        });
    std::iter::once(qualify(&package))
        .chain(on_demand)
        .find_map(|fqn| file_without_class(db, file, &fqn).map(|f| (fqn, f)))
}

/// Whether the first entry of `file`'s source path that holds a
/// `module-info.java` at its root declares a module there, which javac's
/// `ModuleFinder.findSingleModule` reads as the module a single-module
/// compilation compiles when none of its files is a descriptor.
pub fn module_on_source_path(db: &dyn Db, file: FileId) -> bool {
    let Some(entries) = db.source_paths().and_then(|p| p.entries_of(db, file)) else {
        return false;
    };
    let by_path = source_path_files_by_path(db);
    entries
        .iter()
        .find_map(|entry| {
            by_path
                .get(under(entry, "module-info.java").as_str())
                .copied()
        })
        .and_then(|id| db.lookup_file(id))
        .is_some_and(|descriptor| {
            vlie_def::queries::item_tree(db, descriptor)
                .items
                .iter()
                .any(|item| matches!(item, vlie_def::Item::Module(_)))
        })
}

/// Whether logical `path` lies under an entry of `file`'s source path.
pub fn on_source_path(db: &dyn Db, file: FileId, path: &str) -> bool {
    let Some(entries) = db.source_paths().and_then(|p| p.entries_of(db, file)) else {
        return false;
    };
    entries.iter().any(|entry| {
        path.strip_prefix(entry.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// Whether a directory `package` of an entry of `file`'s source path lists a
/// Java file, which makes the package exist for javac.
pub fn package_on_source_path(db: &dyn Db, file: FileId, package: &str) -> bool {
    let Some(entries) = db.source_paths().and_then(|p| p.entries_of(db, file)) else {
        return false;
    };
    let by_path = source_path_files_by_path(db);
    let dirs: Vec<String> = entries
        .iter()
        .map(|entry| under(entry, &package.replace('.', "/")) + "/")
        .collect();
    by_path.keys().any(|path| {
        dirs.iter().any(|dir| {
            path.strip_prefix(dir.as_str())
                .is_some_and(|rest| !rest.contains('/'))
        })
    })
}
