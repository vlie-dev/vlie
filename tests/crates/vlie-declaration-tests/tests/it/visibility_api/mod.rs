// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The visibility crate's public answers over small project models.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use parking_lot::Mutex;
use smol_str::SmolStr;
use vlie_declaration_visibility::module_import_packages;
use vlie_salsa::{
    AddExports, Compilation, CompilationId, CompilerOptions, FileCompilations, FileId,
    JavacOptions, Language, ModuleAssignments, SourcePaths, TestDb, VlieDatabase,
};

mod archive_keys;
mod archive_views;
mod compilation_scope;
mod module_archives;
mod module_imports;
mod module_ownership;
mod module_path;
mod source_path;

/// The compilation `module/name` names.
fn id(text: &str) -> CompilationId {
    let (module, name) = text.split_once('/').expect("module/name");
    CompilationId {
        module: module.into(),
        name: name.into(),
    }
}

fn ids(texts: &[&str]) -> Vec<CompilationId> {
    texts.iter().map(|text| id(text)).collect()
}

fn names(texts: &[&str]) -> Vec<SmolStr> {
    texts.iter().map(SmolStr::new).collect()
}

/// The packages `import module <module>;` brings into `from`.
fn imported(db: &VlieDatabase, from: FileId, module: &str) -> Option<Vec<String>> {
    let packages = module_import_packages(db, from, module)?;
    Some(packages.iter().map(ToString::to_string).collect())
}

/// An `--add-exports` of `module`'s `package` to `targets`.
fn add_exports(module: &str, package: &str, targets: &[&str]) -> AddExports {
    AddExports {
        module: module.into(),
        package: package.into(),
        targets: names(targets),
    }
}

/// A project model and its files, which `seal` turns into database inputs.
#[derive(Default)]
struct World {
    db: TestDb,
    files: BTreeMap<FileId, CompilationId>,
    table: BTreeMap<CompilationId, Compilation>,
    tests: BTreeSet<CompilationId>,
    releases: BTreeMap<CompilationId, u16>,
    modules: BTreeMap<FileId, SmolStr>,
    edges: BTreeMap<SmolStr, Vec<SmolStr>>,
}

impl World {
    /// Records the compilation `text`, which sees `depends_on`.
    fn compile(&mut self, text: &str, depends_on: &[&str]) -> &mut Compilation {
        let compilation = self.table.entry(id(text)).or_default();
        compilation.depends_on = ids(depends_on);
        compilation
    }

    /// States which modules `module` depends on.
    fn depend(&mut self, module: &str, on: &[&str]) {
        self.edges.insert(module.into(), names(on));
    }

    /// Adds a file of `owner`: a compilation `module/name`, a bare module,
    /// or nothing for a file the model doesn't know.
    fn add(&mut self, owner: &str, path: &str, text: &str) -> FileId {
        let language = match path.rsplit('.').next() {
            Some("kt") => Language::Kotlin,
            Some("kts") => Language::KotlinScript,
            _ => Language::Java,
        };
        let (_, file) = self.db.add_file_at(path, text, language);
        let module = owner.split('/').next().unwrap_or_default();
        if !module.is_empty() {
            self.modules.insert(file, module.into());
        }
        if owner.contains('/') {
            self.files.insert(file, id(owner));
        }
        file
    }

    /// Adds an empty Java file of `owner` at a path of its own.
    fn file(&mut self, owner: &str) -> FileId {
        let path = format!("src/{}/{}.java", owner, self.modules.len());
        self.add(owner, &path, "class C {}")
    }

    /// Sets the workspace, the compilations and the module edges.
    fn seal(&mut self) -> &VlieDatabase {
        self.db.seal_workspace();
        if !self.table.is_empty() {
            self.table();
        }
        if !self.modules.is_empty() || !self.edges.is_empty() {
            let modules =
                ModuleAssignments::new(self.db.db(), self.modules.clone(), self.edges.clone());
            self.db.set_module_assignments(modules);
        }
        self.db.db()
    }

    /// Sets the compilation table as it stands.
    fn table(&mut self) -> FileCompilations {
        let table = FileCompilations::builder(self.files.clone(), self.table.clone())
            .tests(self.tests.clone())
            .jar_releases(self.releases.clone())
            .new(self.db.db());
        self.db.set_file_compilations(table);
        table
    }

    /// Compiles every file with `options`.
    fn options(&mut self, options: JavacOptions) {
        let options = CompilerOptions::new(
            self.db.db(),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(options),
            BTreeMap::new(),
            Arc::from([]),
        );
        self.db.set_compiler_options(options);
    }

    /// Gives each compilation or module of `entries` its source path and
    /// reads `files` from one alone.
    fn source_paths(&mut self, entries: &[(&str, Option<&[&str]>)], files: &[FileId]) {
        let (compilations, modules): (Vec<_>, Vec<_>) =
            entries.iter().partition(|(owner, _)| owner.contains('/'));
        let modules = modules
            .into_iter()
            .filter_map(|&(owner, path)| Some((owner.into(), names(path?))))
            .collect();
        let compilations = compilations
            .into_iter()
            .map(|&(owner, path)| (id(owner), path.map(names)))
            .collect();
        let paths = SourcePaths::builder(modules, None, files.iter().copied().collect())
            .by_compilation(compilations)
            .new(self.db.db());
        self.db.set_source_paths(paths);
    }
}

/// The queries a database executes, by name.
#[derive(Clone, Default)]
struct Executed(Arc<Mutex<Option<Vec<String>>>>);

impl Executed {
    fn database(&self) -> TestDb {
        TestDb::with_logs(Arc::clone(&self.0))
    }

    /// How often `run` executes each of `queries`.
    fn during<const N: usize>(&self, queries: [&str; N], run: impl FnOnce()) -> [usize; N] {
        *self.0.lock() = Some(Vec::new());
        run();
        let log = self.0.lock().take().expect("the log set above");
        queries.map(|query| {
            let call = format!("{query}(");
            log.iter().filter(|event| event.contains(&call)).count()
        })
    }
}
