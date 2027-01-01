// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compilation membership for Java and Kotlin source files, as the project
//! model groups them.

use smol_str::SmolStr;
use vlie_salsa::{CompilationId, Db, FileId};

/// The source files belonging to one compilation in the project model.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CompilationScope {
    /// A compilation the model records.
    Compilation(CompilationId),
    /// A build module the model gives no compilations.
    BuildModule(SmolStr),
    /// The workspace, which the model splits into neither.
    Workspace,
}

impl CompilationScope {
    /// The compilation scope `file` belongs to: its recorded compilation, else
    /// its build module, else the workspace.
    pub fn of(db: &dyn Db, file: FileId) -> Self {
        if let Some(id) = db
            .file_compilations()
            .and_then(|fc| fc.compilation_of(db, file))
        {
            return Self::Compilation(id);
        }
        match db.module_assignments().and_then(|a| a.module_of(db, file)) {
            Some(module) => Self::BuildModule(module),
            None => Self::Workspace,
        }
    }
}

/// Whether `file` and `other` share a compilation scope.
pub fn same_compilation(db: &dyn Db, file: FileId, other: FileId) -> bool {
    CompilationScope::of(db, file) == CompilationScope::of(db, other)
}
