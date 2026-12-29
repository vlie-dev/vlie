// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workspace's files by module (SPC-0270). Every per-module table reads
//! its files here, so an edit recomputes only the tables of its own module.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_salsa::{Db, FileId};

/// A module of the workspace: the unit that one symbol FST, one set of
/// trigram postings and one table of top-level Kotlin declarations index.
#[salsa::interned]
pub struct SymbolUnit {
    /// The module's name, empty for files no module claims.
    #[returns(ref)]
    pub module: SmolStr,
}

/// The workspace's files grouped by module, the modules in the order their
/// first file comes and each module's files in workspace order: one scan of
/// the workspace that every per-module join shares.
#[derive(Debug, Default, PartialEq, Eq)]
struct ModulePartition {
    modules: Vec<(SmolStr, Arc<[FileId]>)>,
    index_by_module: FxHashMap<SmolStr, usize>,
}

impl ModulePartition {
    /// The files of `module`, empty for a module the workspace has none of.
    fn files(&self, module: &str) -> Arc<[FileId]> {
        self.index_by_module
            .get(module)
            .map_or_else(|| Arc::from([]), |&index| self.modules[index].1.clone())
    }
}

/// The workspace's [`ModulePartition`]. A file added or moved between
/// modules recomputes it, and each module's [`unit_files`] backdates
/// unless its own files changed.
#[salsa::tracked(returns(clone))]
fn module_partition(db: &dyn Db) -> Arc<ModulePartition> {
    let assignments = db.module_assignments();
    let mut modules: Vec<(SmolStr, Vec<FileId>)> = Vec::new();
    let mut index_by_module: FxHashMap<SmolStr, usize> = FxHashMap::default();
    if let Some(workspace) = db.workspace() {
        for &file in workspace.files(db).iter() {
            let module = assignments
                .and_then(|m| m.module_of(db, file))
                .unwrap_or_default();
            if let Some(&idx) = index_by_module.get(&module) {
                modules[idx].1.push(file);
            } else {
                let idx = modules.len();
                index_by_module.insert(module.clone(), idx);
                modules.push((module, vec![file]));
            }
        }
    }
    Arc::new(ModulePartition {
        index_by_module,
        modules: modules
            .into_iter()
            .map(|(module, files)| (module, files.into()))
            .collect(),
    })
}

/// The modules of the workspace, each once, in the order their first file
/// comes.
#[salsa::tracked(returns(ref))]
pub fn symbol_units<'db>(db: &'db dyn Db) -> Box<[SymbolUnit<'db>]> {
    module_partition(db)
        .modules
        .iter()
        .map(|(module, _)| SymbolUnit::new(db, module.clone()))
        .collect()
}

/// The files of one module, in workspace order, which every per-module join
/// reads.
#[salsa::tracked(returns(clone))]
pub fn unit_files<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> Arc<[FileId]> {
    module_partition(db).files(unit.module(db))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use parking_lot::Mutex;
    use salsa::Setter;
    use vlie_salsa::{ModuleAssignments, TestDb};

    use super::*;

    #[salsa::tracked(returns(copy))]
    fn partition_file_count<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> usize {
        unit_files(db, unit).len()
    }

    #[test]
    fn moving_a_file_backdates_the_unaffected_module_partition() {
        let logs = Arc::new(Mutex::new(Some(Vec::new())));
        let mut fixture = TestDb::with_logs(logs.clone());
        let (_, java) = fixture.add_java("class A {}");
        let (_, kotlin) = fixture.add_kotlin("class B");
        let (_, loose) = fixture.add_java("class C {}");
        fixture.seal_workspace();
        let assignments = ModuleAssignments::new(
            fixture.db(),
            BTreeMap::from([(java, "java".into()), (kotlin, "kotlin".into())]),
            BTreeMap::new(),
        );
        fixture.db_mut().set_module_assignments(assignments);
        let snapshot =
            |db: &dyn Db, name: &str| unit_files(db, SymbolUnit::new(db, SmolStr::new(name)));
        let before = snapshot(fixture.db(), "java");
        assert_eq!(&*before, &[java]);
        assert_eq!(&*snapshot(fixture.db(), ""), &[loose]);
        let count = |db: &dyn Db, name: &str| {
            partition_file_count(db, SymbolUnit::new(db, SmolStr::new(name)))
        };
        assert_eq!(count(fixture.db(), "java"), 1);
        assert_eq!(count(fixture.db(), "kotlin"), 1);
        logs.lock().as_mut().unwrap().clear();
        assignments
            .set_by_file(fixture.db_mut())
            .to(BTreeMap::from([
                (java, "java".into()),
                (kotlin, "kotlin".into()),
                (loose, "kotlin".into()),
            ]));
        let db = fixture.db();
        assert_eq!(&*before, &*snapshot(db, "java"));
        assert_eq!(count(db, "java"), 1);
        {
            let logs = logs.lock();
            let executed = logs.as_ref().unwrap();
            assert!(
                !executed
                    .iter()
                    .any(|entry| entry.contains("partition_file_count")),
                "{executed:#?}"
            );
        }
        assert_eq!(count(db, "kotlin"), 2);
        assert_eq!(&*snapshot(db, "kotlin"), &[kotlin, loose]);
        assert!(snapshot(db, "").is_empty());
        assert_eq!(
            symbol_units(db)
                .iter()
                .map(|unit| unit.module(db).as_str())
                .collect::<Vec<_>>(),
            ["java", "kotlin"]
        );
    }
}
