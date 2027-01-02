// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What javac finds on a compilation's source path when it looks a class up
//! by name (ADR-0570).
//!
//! javac reads a class `p.C` from the source path as the file `p/C.java`
//! under one of its entries, and a package `p` exists once a directory `p`
//! of an entry lists a file. A source path file that declares no class `p.C`
//! is what javac reports as `cant.access` with `bad.source.file.header`.

use std::borrow::Cow;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::{SmolStr, format_smolstr};
use vlie_salsa::{Db, FileId};

use vlie_name_resolution::import_map::FileImportMap;
use vlie_name_resolution::types::StarImportSource;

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

/// Parent directory of each source path file, so [`package_on_source_path`]
/// runs in `O(entries)` instead of scanning every source path file.
#[salsa::tracked(returns(clone))]
fn source_path_dirs(db: &dyn Db) -> Arc<FxHashSet<SmolStr>> {
    let by_path = source_path_files_by_path(db);
    Arc::new(
        by_path
            .keys()
            .map(|path| SmolStr::new(parent_dir(path.as_str())))
            .collect(),
    )
}

/// The parent directory of a logical file path, matching [`under`]'s layout:
/// `""` for a bare relative file (`A.java`), `"/"` for a root file (`/A.java`),
/// and the prefix before the last `/` otherwise.
fn parent_dir(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) => "/",
        Some((dir, _)) => dir,
        None => "",
    }
}

/// `entry/relative`, or `relative` for the empty entry the gold harness and
/// a relative root can name. Trailing slashes on `entry` (including root `"/"`)
/// are normalized so joining never produces `//`.
fn under(entry: &str, relative: &str) -> String {
    if entry.is_empty() {
        relative.to_string()
    } else if entry.ends_with('/') {
        let trimmed = entry.trim_end_matches('/');
        format!("{trimmed}/{relative}")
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
    file_without_class_in(db, &entries, &by_path, fqn)
}

fn file_without_class_in(
    db: &dyn Db,
    entries: &[SmolStr],
    by_path: &FxHashMap<SmolStr, FileId>,
    fqn: &str,
) -> Option<SmolStr> {
    let relative = format!("{}.java", fqn.replace('.', "/"));
    let (package, simple) = fqn.rsplit_once('.').unwrap_or(("", fqn));
    let found = entries
        .iter()
        .find_map(|entry| by_path.get(under(entry, &relative).as_str()).copied())?;
    let source = db.lookup_file(found)?;
    let tree = vlie_item_tree::queries::item_tree(db, source);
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
            vlie_item_tree::Item::Class(class) => {
                class.name.as_ref().is_some_and(|n| n.as_str() == simple)
            }
            _ => false,
        });
    if declares {
        return None;
    }
    Some(format_smolstr!("{simple}.java"))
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
    let entries = db.source_paths()?.entries_of(db, file)?;
    let by_path = source_path_files_by_path(db);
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
            format_smolstr!("{package}.{name}")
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
        .find_map(|fqn| file_without_class_in(db, &entries, &by_path, &fqn).map(|f| (fqn, f)))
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
            vlie_item_tree::queries::item_tree(db, descriptor)
                .items
                .iter()
                .any(|item| matches!(item, vlie_item_tree::Item::Module(_)))
        })
}

/// Whether logical `path` lies under an entry of `file`'s source path.
pub fn on_source_path(db: &dyn Db, file: FileId, path: &str) -> bool {
    let Some(entries) = db.source_paths().and_then(|p| p.entries_of(db, file)) else {
        return false;
    };
    vlie_salsa::SourcePaths::entry_of(&entries, path).is_some()
}

/// Whether a directory `package` of an entry of `file`'s source path lists a
/// Java file, which makes the package exist for javac.
pub fn package_on_source_path(db: &dyn Db, file: FileId, package: &str) -> bool {
    let Some(entries) = db.source_paths().and_then(|p| p.entries_of(db, file)) else {
        return false;
    };
    let dirs = source_path_dirs(db);
    let rel = package.replace('.', "/");
    entries.iter().any(|entry| {
        let dir = if rel.is_empty() {
            if entry.is_empty() {
                Cow::Borrowed("")
            } else {
                let trimmed = entry.trim_end_matches('/');
                Cow::Borrowed(if trimmed.is_empty() { "/" } else { trimmed })
            }
        } else {
            Cow::Owned(under(entry, &rel))
        };
        dirs.contains(dir.as_ref())
    })
}
