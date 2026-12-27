// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compilation membership for Java files: which files javac compiles in one
//! run, as the project model groups them.

use smol_str::SmolStr;
use vlie_salsa::{CompilationId, Db, FileId};

/// The files javac compiles in one run, as the project model groups them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum CompilationScope {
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
    pub(crate) fn of(db: &dyn Db, file: FileId) -> Self {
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

/// Whether `file` and `other` compile in one javac run.
pub(crate) fn same_compilation(db: &dyn Db, file: FileId, other: FileId) -> bool {
    CompilationScope::of(db, file) == CompilationScope::of(db, other)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use vlie_salsa::{Compilation, CompilationId, FileCompilations, ModuleAssignments, TestDb};

    use super::{CompilationScope, same_compilation};

    fn compilation(module: &str, name: &str) -> CompilationId {
        CompilationId {
            module: module.into(),
            name: name.into(),
        }
    }

    #[test]
    fn same_compilation_is_symmetric_across_all_scopes() {
        let mut db = TestDb::new();
        let (_, comp_main_a) = db.add_java("class A {}");
        let (_, comp_main_b) = db.add_java("class B {}");
        let (_, comp_test) = db.add_java("class C {}");
        let (_, mod_app_a) = db.add_java("class D {}");
        let (_, mod_app_b) = db.add_java("class E {}");
        let (_, mod_lib) = db.add_java("class F {}");
        let (_, ws_a) = db.add_java("class G {}");
        let (_, ws_b) = db.add_java("class H {}");
        db.seal_workspace();

        let main_id = compilation(":app", "main");
        let test_id = compilation(":app", "test");
        let compilations = FileCompilations::new(
            db.db(),
            BTreeMap::from([
                (comp_main_a, main_id.clone()),
                (comp_main_b, main_id.clone()),
                (comp_test, test_id.clone()),
            ]),
            BTreeMap::from([
                (main_id.clone(), Compilation::default()),
                (test_id, Compilation::default()),
            ]),
        );
        db.db_mut().set_file_compilations(compilations);

        let modules = ModuleAssignments::new(
            db.db(),
            BTreeMap::from([
                (comp_main_a, ":app".into()),
                (comp_main_b, ":app".into()),
                (comp_test, ":app".into()),
                (mod_app_a, ":app".into()),
                (mod_app_b, ":app".into()),
                (mod_lib, ":lib".into()),
            ]),
            BTreeMap::new(),
        );
        db.db_mut().set_module_assignments(modules);

        assert_eq!(
            CompilationScope::of(db.db(), comp_main_a),
            CompilationScope::Compilation(main_id)
        );
        assert_eq!(
            CompilationScope::of(db.db(), mod_app_a),
            CompilationScope::BuildModule(":app".into())
        );
        assert_eq!(
            CompilationScope::of(db.db(), ws_a),
            CompilationScope::Workspace
        );

        // Same scope matches.
        assert!(same_compilation(db.db(), comp_main_a, comp_main_b));
        assert!(same_compilation(db.db(), mod_app_a, mod_app_b));
        assert!(same_compilation(db.db(), ws_a, ws_b));

        // Different scopes never match in either direction.
        for (a, b) in [
            (comp_main_a, comp_test),
            (comp_main_a, mod_app_a),
            (comp_main_a, ws_a),
            (mod_app_a, mod_lib),
            (mod_app_a, ws_a),
        ] {
            assert!(!same_compilation(db.db(), a, b));
            assert!(!same_compilation(db.db(), b, a));
        }
    }
}
