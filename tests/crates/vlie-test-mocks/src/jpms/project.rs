// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A workspace in memory with the build facts JPMS queries read.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::{JavaVersion, Language, TargetVersions};
use vlie_salsa::{
    ClassOutputDirectory, ClasspathInput, Compilation, CompilationId, CompilerOptions,
    FileCompilations, JavacOptions, KotlincOptions, LanguageVersions, ModulePlacement,
    ModulePlacements, SourceFile, SourcePaths, TestDb,
};

use super::archives::Archives;

struct ProjectFile {
    path: String,
    text: String,
    file: SourceFile,
}

/// A sealed workspace of source files.
pub struct Project {
    /// The database holding this fixture.
    pub db: TestDb,
    files: Vec<ProjectFile>,
    archives: Option<Archives>,
}

impl Project {
    /// The workspace of `files`, each a logical path and its text.
    pub fn new(files: &[(&str, &str)]) -> Self {
        Self::in_database(TestDb::new(), files)
    }

    /// [`Self::new`] in a database a test observes.
    pub fn in_database(mut db: TestDb, files: &[(&str, &str)]) -> Self {
        let files = files
            .iter()
            .map(|(path, text)| {
                let language = match path.rsplit('.').next() {
                    Some("kt") => Language::Kotlin,
                    _ => Language::Java,
                };
                ProjectFile {
                    path: path.to_string(),
                    text: text.to_string(),
                    file: db.add_file_at(path, text, language).0,
                }
            })
            .collect();
        db.seal_workspace();
        Self {
            db,
            files,
            archives: None,
        }
    }

    fn entry(&self, path: &str) -> &ProjectFile {
        self.files
            .iter()
            .find(|entry| entry.path == path)
            .unwrap_or_else(|| panic!("no file {path}"))
    }

    /// The source file at the logical workspace path.
    pub fn file(&self, path: &str) -> SourceFile {
        self.entry(path).file
    }

    /// Replaces the text of the file at `path`.
    pub fn edit(&mut self, path: &str, text: &str) {
        let file = self.file(path);
        self.db.set_file_text(file, text);
        for entry in self.files.iter_mut().filter(|entry| entry.path == path) {
            entry.text = text.to_string();
        }
    }

    /// Puts `archives` on the class path.
    pub fn with_archives(mut self, archives: Archives) -> Self {
        let pool = Arc::from(archives.entries.clone());
        let classpath = ClasspathInput::new(self.db.db(), pool);
        self.db.db_mut().set_classpath(classpath);
        archives.install(self.db.db_mut());
        self.archives = Some(archives);
        self
    }

    /// Adds another fixture pool's archive bytes without changing the pool's
    /// entries or its base path. Tests can then edit the classpath explicitly.
    pub fn add_archive_sources(&mut self, archives: &Archives) {
        let pool = self.archives.get_or_insert_with(Archives::new);
        pool.include_sources(archives);
        pool.install(self.db.db_mut());
    }

    /// The javac arguments of every file, in which `{lib}` stands for the
    /// directory of the archives.
    pub fn javac(mut self, args: &[&str]) -> Self {
        let lib = self
            .archives
            .as_ref()
            .map(|archives| archives.path("").display().to_string())
            .unwrap_or_default();
        let args: Vec<String> = args.iter().map(|arg| arg.replace("{lib}/", &lib)).collect();
        let options = CompilerOptions::new(
            self.db.db(),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(JavacOptions::parse(&args)),
            BTreeMap::new(),
            Arc::default(),
        );
        self.db.db_mut().set_compiler_options(options);
        self
    }

    /// The Java language level every file compiles at.
    pub fn java(mut self, level: u8) -> Self {
        let versions = TargetVersions {
            java: JavaVersion(level),
            ..TargetVersions::default()
        };
        let versions = LanguageVersions::new(self.db.db(), BTreeMap::new(), versions);
        self.db.db_mut().set_language_versions(versions);
        self
    }

    /// Places each of `files` in the module directory `root` of a module
    /// source path, whose module the directory's name is.
    pub fn on_module_source_path(self, files: &[(&str, &str)]) -> Self {
        let placed: Vec<_> = files
            .iter()
            .map(|(path, root)| {
                let name = root.rsplit('/').next().unwrap_or(root);
                let placement = ModulePlacement::SourcePath {
                    name: SmolStr::new(name),
                    root: SmolStr::new(root),
                };
                (*path, placement)
            })
            .collect();
        self.placed(placed)
    }

    /// Installs the specified files' JPMS placements.
    pub fn placed(mut self, files: Vec<(&str, ModulePlacement)>) -> Self {
        let by_file = files
            .into_iter()
            .map(|(path, placement)| (self.file(path).file_id(self.db.db()), placement))
            .collect();
        let placements = ModulePlacements::new(self.db.db(), by_file);
        self.db.db_mut().set_module_placements(placements);
        self
    }

    /// Records the compilation that compiles each of `files`, each with the
    /// class output directory it writes, when one is given.
    pub fn compiled(mut self, files: &[(&str, &str)], output: Option<&str>) -> Self {
        let id = |name: &str| CompilationId {
            module: SmolStr::new(name),
            name: SmolStr::new("main"),
        };
        let by_file = files
            .iter()
            .map(|(path, name)| (self.file(path).file_id(self.db.db()), id(name)))
            .collect();
        let class_output_dir = match output {
            Some(dir) => ClassOutputDirectory::Present(PathBuf::from(dir)),
            None => ClassOutputDirectory::Unknown,
        };
        let compilations = files
            .iter()
            .map(|(_, name)| {
                let compilation = Compilation {
                    class_output_dir: class_output_dir.clone(),
                    ..Compilation::default()
                };
                (id(name), compilation)
            })
            .collect();
        let table = FileCompilations::new(self.db.db(), by_file, compilations);
        self.db.db_mut().set_file_compilations(table);
        self
    }

    /// Compiles every file in one compilation, whose kotlinc is given `args`.
    pub fn kotlinc(mut self, args: &[&str]) -> Self {
        let id = CompilationId {
            module: SmolStr::new(":app"),
            name: SmolStr::new("main"),
        };
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let compilation = Compilation {
            kotlinc: Some(Arc::new(KotlincOptions::parse(&args))),
            ..Compilation::default()
        };
        let by_file = self
            .files
            .iter()
            .map(|entry| (entry.file.file_id(self.db.db()), id.clone()))
            .collect();
        let compilations = BTreeMap::from([(id, compilation)]);
        let table = FileCompilations::new(self.db.db(), by_file, compilations);
        self.db.db_mut().set_file_compilations(table);
        self
    }

    /// Gives every file the source path `entries`, which `only` lie on
    /// without being compiled.
    pub fn source_path(mut self, entries: &[&str], only: &[&str]) -> Self {
        let files = only
            .iter()
            .map(|path| self.file(path).file_id(self.db.db()))
            .collect();
        let entries = entries.iter().map(SmolStr::new).collect();
        let paths = SourcePaths::new(self.db.db(), BTreeMap::new(), Some(entries), files);
        self.db.db_mut().set_source_paths(paths);
        self
    }

    /// The fixture text at `path`, also updated by [`Self::edit`].
    pub fn source_text(&self, path: &str) -> &str {
        &self.entry(path).text
    }
}
