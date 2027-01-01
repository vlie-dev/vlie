// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Raw Kotlin source facade names and groups of multifile parts.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_item_tree::file_types::indexed_file_types;
use vlie_salsa::{Db, DeclOrigin, FileId, FqName, TypeId};

/// The name of the facade class a Kotlin source file's top-level functions
/// and properties compile into, `BoxKt` for `Box.kt` or the name
/// `@file:JvmName` gives, or `None` for a Java file or a Kotlin file without
/// top-level members (SPC-0600, REQ-9913).
pub fn source_facade_name(db: &dyn Db, file: vlie_salsa::SourceFile) -> Option<SmolStr> {
    if !matches!(file.language(db), vlie_salsa::Language::Kotlin) {
        return None;
    }
    indexed_file_types(db, file).kotlin_facade.clone()
}

/// One facade class Java sees, with the Kotlin source files kotlinc compiles
/// into it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SourceFacadeClass {
    pub(super) package: SmolStr,
    pub(super) name: SmolStr,
    /// The build module of its files, `None` where it isn't known.
    module: Option<SmolStr>,
    /// Its parts, one file, or every file of a multi-file class, in path
    /// order.
    pub(super) files: Vec<FileId>,
}

/// The facade classes of the workspace's Kotlin files. The files of one
/// module whose facades share a package and a name are one class, as kotlinc
/// merges the files of a `@file:JvmMultifileClass` (and refuses two files
/// that clash without one). Sorted by package, name, module and path, so no
/// lookup depends on the order the workspace lists its files in.
#[salsa::tracked(returns(clone))]
pub(super) fn source_facade_classes(db: &dyn Db) -> Arc<[SourceFacadeClass]> {
    let Some(workspace) = db.workspace() else {
        return Arc::from([]);
    };
    let assignments = db.module_assignments();
    let mut parts: Vec<_> = workspace
        .files(db)
        .iter()
        .filter(|&&file| vlie_salsa::declaring_file(db, file) == file)
        .filter_map(|&file| {
            let source = db.lookup_file(file)?;
            let fqn = source_facade(db, source)?.fqn(db);
            let module = assignments.and_then(|a| a.module_of(db, file));
            Some((
                fqn.package.clone(),
                fqn.class_path.first()?.clone(),
                module,
                db.file_compilations()
                    .and_then(|t| t.compilation_of(db, file))
                    .map(|id| id.name),
                crate::source_callables::source_file_is_multifile(db, source),
                source.path(db).to_string(),
                file,
            ))
        })
        .collect();
    parts.sort();
    let mut classes: Vec<SourceFacadeClass> = Vec::new();
    let mut previous = None;
    for (package, name, module, compilation, multifile, _, file) in parts {
        let merge = multifile && previous.as_ref() == Some(&compilation);
        previous = multifile.then_some(compilation);
        match classes.last_mut() {
            Some(class)
                if merge
                    && class.package == package
                    && class.name == name
                    && class.module == module =>
            {
                class.files.push(file);
            }
            _ => classes.push(SourceFacadeClass {
                package,
                name,
                module,
                files: vec![file],
            }),
        }
    }
    Arc::from(classes)
}

/// The source facade parts in the group containing `file`, without resolving declarations.
pub fn source_facade_parts_for_file<'db>(
    db: &'db dyn Db,
    file: FileId,
    package: &str,
    name: &str,
) -> Option<Vec<TypeId<'db>>> {
    let classes = source_facade_classes(db);
    let key = (package, name);
    let start = classes.partition_point(|c| (c.package.as_str(), c.name.as_str()) < key);
    let Some(class) = classes[start..]
        .iter()
        .take_while(|c| (c.package.as_str(), c.name.as_str()) == key)
        .find(|c| c.files.contains(&file))
    else {
        return None;
    };
    Some(
        class
            .files
            .iter()
            .filter_map(|&part| source_facade(db, db.lookup_file(part)?))
            .collect(),
    )
}

/// The facade class of a Kotlin source file, as Java names it, or `None`
/// where the file has none (see [`source_facade_name`]).
pub fn source_facade<'db>(db: &'db dyn Db, file: vlie_salsa::SourceFile) -> Option<TypeId<'db>> {
    if !matches!(file.language(db), vlie_salsa::Language::Kotlin) {
        return None;
    }
    let types = indexed_file_types(db, file);
    let name = types.kotlin_facade.as_ref()?;
    let fqn = FqName::new(types.package.clone(), Box::new([name.clone()]));
    Some(TypeId::new(db, DeclOrigin::Source(file.file_id(db)), fqn))
}
