// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The workspace type index crate's public answers over small workspaces.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use parking_lot::Mutex;
use smol_str::SmolStr;
use vlie_salsa::{
    Compilation, CompilationId, DeclOrigin, FileCompilations, FileId, Language, ModuleAssignments,
    SourceFile, TestDb, TypeId, VlieDatabase,
};

mod source_callables;
mod source_facades;
mod stored_trees;
mod workspace_types;

/// The compilation `module/name` names.
fn id(text: &str) -> CompilationId {
    let (module, name) = text.split_once('/').expect("module/name");
    CompilationId {
        module: module.into(),
        name: name.into(),
    }
}

fn language(path: &str) -> Language {
    match path.rsplit('.').next() {
        Some("kt") => Language::Kotlin,
        Some("kts") => Language::KotlinScript,
        _ => Language::Java,
    }
}

/// What a source type is, as its file's position in the workspace and its
/// name.
fn origin(db: &VlieDatabase, id: TypeId<'_>) -> (u32, String) {
    let DeclOrigin::Source(file) = id.origin(db) else {
        panic!("not a source type: {id:?}");
    };
    (file.index(), id.fqn(db).display())
}

/// A workspace whose files carry their position as their file identity.
#[derive(Default)]
struct Workspace {
    db: TestDb,
    sources: Vec<SourceFile>,
    modules: BTreeMap<FileId, SmolStr>,
    files: BTreeMap<FileId, CompilationId>,
    table: BTreeMap<CompilationId, Compilation>,
    edges: BTreeMap<SmolStr, Vec<SmolStr>>,
    /// The directories a disk scan read, empty for a workspace in memory.
    roots: BTreeSet<SmolStr>,
    log: Arc<Mutex<Option<Vec<String>>>>,
}

impl Workspace {
    /// Each file's owner, path and text. An owner is a compilation
    /// `module/name`, a bare module, or nothing.
    fn of(files: &[(&str, &str, &str)]) -> Self {
        let log = Arc::new(Mutex::new(None));
        let mut workspace = Self {
            db: TestDb::with_logs(Arc::clone(&log)),
            log,
            ..Self::default()
        };
        for (owner, path, text) in files {
            workspace.add(owner, path, text);
        }
        workspace
    }

    fn add(&mut self, owner: &str, path: &str, text: &str) -> FileId {
        let (source, file) = self.db.add_file_at(path, text, language(path));
        self.sources.push(source);
        let module = owner.split('/').next().unwrap_or_default();
        if !module.is_empty() {
            self.modules.insert(file, module.into());
        }
        if owner.contains('/') {
            self.files.insert(file, id(owner));
            self.table.entry(id(owner)).or_default();
        }
        file
    }

    /// The compilation `name` refines `base`.
    fn refine(&mut self, name: &str, base: &str) {
        let compilation = self.table.entry(id(name)).or_default();
        compilation.kmp_depends_on.push(id(base));
    }

    fn seal(&mut self) -> &VlieDatabase {
        self.db.seal_workspace();
        if !self.table.is_empty() {
            let table =
                FileCompilations::builder(self.files.clone(), self.table.clone()).new(self.db.db());
            self.db.set_file_compilations(table);
        }
        if !self.modules.is_empty() {
            let modules = ModuleAssignments::builder(self.modules.clone(), self.edges.clone())
                .workspace_roots(self.roots.clone())
                .new(self.db.db());
            self.db.set_module_assignments(modules);
        }
        self.db.db()
    }

    /// The identity of the file at position `at`.
    fn file(&self, at: usize) -> FileId {
        self.sources[at].file_id(self.db.db())
    }

    /// Replaces the text of the file at position `at`.
    fn edit(&mut self, at: usize, text: &str) {
        self.db.set_file_text(self.sources[at], text);
    }

    /// How often `run` executes each of `queries`.
    fn executed<const N: usize>(
        &self,
        queries: [&str; N],
        run: impl FnOnce(&VlieDatabase),
    ) -> [usize; N] {
        *self.log.lock() = Some(Vec::new());
        run(self.db.db());
        let log = self.log.lock().take().expect("the log set above");
        queries.map(|query| {
            let call = format!("{query}(");
            log.iter().filter(|event| event.contains(&call)).count()
        })
    }
}
