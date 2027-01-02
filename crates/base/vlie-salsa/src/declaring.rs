// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The file that declares what a Kotlin multiplatform view of a shared
//! source file holds.
//!
//! Bootstrap gives a file of a common source set one view (`FileId`) in the
//! source set that owns it and one in each compilation that refines that
//! source set through `kmp_depends_on`, so each platform compilation reads
//! the file in its own resolution context. kotlinc compiles a common source
//! set once and each platform compilation refines it with its `actual`
//! declarations, so the file's declarations have one identity: the view of
//! the least refined compilation is their declaring file, and every
//! refining view maps to it.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_core::FileId;

use crate::{CompilationId, Db, DeclOrigin, FileCompilations};

/// The declaring file of each refining view of a shared source file, keyed
/// by the view. A file that declares its own contents has no entry.
#[derive(Debug, Default, PartialEq, Eq)]
struct DeclaringFiles {
    by_view: FxHashMap<FileId, FileId>,
}

/// The file whose declarations `file` holds: the view of the least refined
/// compilation among the views of `file`'s path whose compilations `file`'s
/// compilation refines along `kmp_depends_on`, or `file` itself when no
/// such view exists. A view of a root two unrelated compilations compile,
/// such as a multi-release variant, keeps its own declarations, because
/// each compilation builds its own classes from it.
pub fn declaring_file(db: &dyn Db, file: FileId) -> FileId {
    let Some(table) = db.file_compilations() else {
        return file;
    };
    // Independent compilations declare their own files. Skip the shared
    // map on this hot path through source declaration interning.
    if table.refinement(db).is_empty() {
        return file;
    }
    declaring_files(db, table)
        .by_view
        .get(&file)
        .copied()
        .unwrap_or(file)
}

/// Whether `a` and `b` hold the same declarations: the same file, or two
/// views of one shared file whose [`declaring_file`] agrees.
pub fn same_declaring_file(db: &dyn Db, a: FileId, b: FileId) -> bool {
    a == b || declaring_file(db, a) == declaring_file(db, b)
}

/// The physical sources with multiple compilation views. Empty logical
/// paths are synthetic inputs and never identify a shared source.
#[salsa::tracked(returns(ref))]
fn shared_sources(db: &dyn Db, workspace: crate::Workspace) -> FxHashMap<SmolStr, Arc<[FileId]>> {
    let mut by_path: FxHashMap<SmolStr, Vec<FileId>> = FxHashMap::default();
    for &file in workspace.files(db).iter() {
        if let Some(source) = db.lookup_file(file)
            && !source.path(db).is_empty()
        {
            by_path
                .entry(source.path(db).clone())
                .or_default()
                .push(file);
        }
    }
    by_path
        .into_iter()
        .filter(|(_, views)| views.len() > 1)
        .map(|(path, views)| (path, Arc::from(views)))
        .collect()
}

/// The views of one physical source in workspace order, including unrelated
/// compilations of the same path. The path-only index is retained across text
/// edits. An unshared or synthetic input has just its own file ID.
pub fn physical_views(db: &dyn Db, file: FileId) -> Arc<[FileId]> {
    if let Some(workspace) = db.workspace()
        && let Some(source) = db.lookup_file(file)
        && let Some(views) = shared_sources(db, workspace).get(source.path(db))
    {
        return Arc::clone(views);
    }
    Arc::from([file])
}

/// Every refining view's declaring file, derived from the workspace's file
/// paths and the compilation table's refinement edges. Reads no file text,
/// so an edit leaves it valid.
#[salsa::tracked(returns(ref))]
fn declaring_files(db: &dyn Db, table: FileCompilations) -> DeclaringFiles {
    let Some(workspace) = db.workspace() else {
        return DeclaringFiles::default();
    };
    let refinement = table.refinement(db);
    let by_file = table.by_file(db);
    let mut by_view = FxHashMap::default();
    for shared in shared_sources(db, workspace).values() {
        let views: Vec<(FileId, &CompilationId)> = shared
            .iter()
            .filter_map(|&file| Some((file, by_file.get(&file)?)))
            .collect();
        // A view declares its contents when its compilation refines no other
        // view's.
        let (declaring, refining): (Vec<_>, Vec<_>) = views
            .iter()
            .copied()
            .partition(|(_, id)| !views.iter().any(|(_, other)| refinement.refines(id, other)));
        for (view, id) in refining {
            // The first in workspace order, where a view refines several.
            if let Some(&(file, _)) = declaring.iter().find(|(_, d)| refinement.refines(id, d)) {
                by_view.insert(view, file);
            }
        }
    }
    DeclaringFiles { by_view }
}

impl DeclOrigin {
    /// The same origin, with the file of a source declaration named by its
    /// [`declaring_file`].
    pub fn in_declaring_file(self, db: &dyn Db) -> Self {
        match self {
            DeclOrigin::Source(file) => DeclOrigin::Source(declaring_file(db, file)),
            DeclOrigin::Anonymous {
                file,
                top_level,
                nesting,
                owner,
                inner,
                anon_index,
            } => DeclOrigin::Anonymous {
                file: declaring_file(db, file),
                top_level,
                nesting,
                owner,
                inner,
                anon_index,
            },
            DeclOrigin::Local {
                file,
                top_level,
                nesting,
                owner,
                inner,
                local_index,
            } => DeclOrigin::Local {
                file: declaring_file(db, file),
                top_level,
                nesting,
                owner,
                inner,
                local_index,
            },
            DeclOrigin::MethodTypeParams {
                file,
                top_level,
                nesting,
                member_index,
            } => DeclOrigin::MethodTypeParams {
                file: declaring_file(db, file),
                top_level,
                nesting,
                member_index,
            },
            DeclOrigin::InnerMethodTypeParams {
                class_origin,
                member_index,
            } => DeclOrigin::InnerMethodTypeParams {
                class_origin: Box::new(class_origin.in_declaring_file(db)),
                member_index,
            },
            DeclOrigin::TypeAliasTypeParams {
                file,
                top_level,
                nesting,
                member_index,
            } => DeclOrigin::TypeAliasTypeParams {
                file: declaring_file(db, file),
                top_level,
                nesting,
                member_index,
            },
            DeclOrigin::LocalFunctionTypeParams {
                file,
                top_level,
                nesting,
                owner,
                inner,
                binding,
            } => DeclOrigin::LocalFunctionTypeParams {
                file: declaring_file(db, file),
                top_level,
                nesting,
                owner,
                inner,
                binding,
            },
            DeclOrigin::Schema {
                mut location,
                columns,
            } => {
                location.file = declaring_file(db, location.file);
                DeclOrigin::Schema { location, columns }
            }
            origin @ (DeclOrigin::Bytecode
            | DeclOrigin::BytecodeMethodTypeParams { .. }
            | DeclOrigin::Error) => origin,
        }
    }
}
