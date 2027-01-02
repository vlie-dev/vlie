// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A workspace in memory with the build facts the crate reads, and a short
//! form of the findings of a compilation.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use smol_str::SmolStr;
use vlie_analysis_compilation::compilation::{CompilationDiagnostic, compilation_diagnostics};
use vlie_core::{FileId, JavaVersion, Language, TargetVersions};
use vlie_diagnostics::{
    Diagnostic, DiagnosticKind, LevelTable, PathGlobs, PathLints, PathOverride, Severity,
};
use vlie_salsa::{
    ClasspathInput, Compilation, CompilationId, CompilerOptions, DiagnosticsConfig,
    ExternalDiagnostic, ExternalDiagnostics, FileCompilations, GeneratedClassFile, JarEntry,
    JavacOptions, LanguageVersions, ModuleAssignments, ModulePlacement, ModulePlacements,
    SourceFile, TestDb,
};

/// A sealed workspace of source files.
///
/// The first directory of a file's path names its build module and the second
/// its compilation, where a test gives the project either.
pub(crate) struct Project {
    pub(crate) db: TestDb,
    files: Vec<(String, SourceFile)>,
    logs: Arc<Mutex<Option<Vec<String>>>>,
}

impl Project {
    /// The workspace of `files`, each a path and its text.
    pub(crate) fn new(files: &[(&str, &str)]) -> Self {
        let logs = Arc::default();
        let mut db = TestDb::with_logs(Arc::clone(&logs));
        let files = files
            .iter()
            .map(|(path, text)| {
                let language = match path.rsplit('.').next() {
                    Some("kt") => Language::Kotlin,
                    _ => Language::Java,
                };
                (path.to_string(), db.add_file_at(path, text, language).0)
            })
            .collect();
        db.seal_workspace();
        Self { db, files, logs }
    }

    pub(crate) fn file(&self, path: &str) -> SourceFile {
        self.files
            .iter()
            .find(|(name, _)| name == path)
            .unwrap_or_else(|| panic!("no file {path}"))
            .1
    }

    pub(crate) fn id(&self, path: &str) -> FileId {
        self.file(path).file_id(self.db.db())
    }

    pub(crate) fn edit(&mut self, path: &str, text: &str) {
        let file = self.file(path);
        self.db.set_file_text(file, text);
    }

    /// What `read` gives, and the names of the queries Salsa executed for it
    /// that contain one of `watched`, in order.
    pub(crate) fn executed<T>(
        &self,
        watched: &[&str],
        read: impl FnOnce(&Self) -> T,
    ) -> (T, Vec<String>) {
        *self.logs.lock() = Some(Vec::new());
        let value = read(self);
        let ran = self.logs.lock().take().unwrap();
        let ran = watched
            .iter()
            .filter(|query| {
                let call = format!("{query}(");
                ran.iter().any(|event| event.contains(&call))
            })
            .map(|query| query.to_string())
            .collect();
        (value, ran)
    }

    /// Gives each file the build module its first directory names, and each of
    /// `modules` the modules it depends on.
    pub(crate) fn modules(mut self, modules: &[(&str, &[&str])]) -> Self {
        let by_file = self
            .files
            .iter()
            .map(|(path, file)| {
                let module = path.split('/').next().unwrap();
                (file.file_id(self.db.db()), SmolStr::new(module))
            })
            .collect();
        let dependencies = modules
            .iter()
            .map(|(module, on)| (SmolStr::new(module), names(on)))
            .collect();
        let assignments = ModuleAssignments::new(self.db.db(), by_file, dependencies);
        self.db.db_mut().set_module_assignments(assignments);
        self
    }

    /// Gives each file the compilation its first two directories name, and the
    /// project `compilations`, each under `module/name`.
    pub(crate) fn compilations(mut self, compilations: &[(&str, Compilation)]) -> Self {
        let by_file = self
            .files
            .iter()
            .map(|(path, file)| (file.file_id(self.db.db()), compilation_id(path)))
            .collect();
        let compilations = compilations
            .iter()
            .map(|(name, compilation)| (compilation_id(name), compilation.clone()))
            .collect();
        let table = FileCompilations::new(self.db.db(), by_file, compilations);
        self.db.db_mut().set_file_compilations(table);
        self
    }

    pub(crate) fn class_path(mut self, archives: &[JarEntry]) -> Self {
        let pool = ClasspathInput::new(self.db.db(), Arc::from(archives));
        self.db.db_mut().set_classpath(pool);
        self
    }

    /// Supplies the archive fixture to the same database that reads the
    /// compilation's class path.
    pub(crate) fn archive_class_path(
        mut self,
        fixture: &crate::class_dirs::Archives,
        entries: &[JarEntry],
    ) -> Self {
        fixture.install(&mut self.db);
        self.class_path(entries)
    }

    pub(crate) fn options(mut self, options: Options) -> Self {
        let options = CompilerOptions::builder(
            options.modules,
            options.compilations,
            options.default,
            BTreeMap::new(),
            options.processor_archives.into(),
        )
        .unpinned_modules(names(&options.unpinned).into_iter().collect())
        .new(self.db.db());
        self.db.db_mut().set_compiler_options(options);
        self
    }

    /// The options every file compiles with.
    pub(crate) fn javac(self, args: &[&str]) -> Self {
        self.options(Options::default().every(args))
    }

    /// The language level every file compiles at.
    pub(crate) fn versions(self, versions: TargetVersions) -> Self {
        self.file_versions(versions, &[])
    }

    /// The language level of each of `own`, and the one of every other file.
    pub(crate) fn file_versions(
        mut self,
        default: TargetVersions,
        own: &[(&str, TargetVersions)],
    ) -> Self {
        let own = own
            .iter()
            .map(|(path, versions)| (self.id(path), *versions))
            .collect();
        let versions = LanguageVersions::new(self.db.db(), own, default);
        self.db.db_mut().set_language_versions(versions);
        self
    }

    pub(crate) fn placed(mut self, files: &[(&str, ModulePlacement)]) -> Self {
        let by_file = files
            .iter()
            .map(|(path, placement)| (self.id(path), placement.clone()))
            .collect();
        let placements = ModulePlacements::new(self.db.db(), by_file);
        self.db.db_mut().set_module_placements(placements);
        self
    }

    pub(crate) fn captured(
        mut self,
        entries: Vec<ExternalDiagnostic>,
        generated: Vec<GeneratedClassFile>,
    ) -> Self {
        let input = ExternalDiagnostics::new(self.db.db(), entries.into(), generated.into());
        self.db.db_mut().set_external_diagnostics(input);
        self
    }

    /// Gives each code the level beside it, `None` to turn it off, in the
    /// files its pattern matches.
    pub(crate) fn levels(mut self, rules: &[(&str, DiagnosticKind, Option<Severity>)]) -> Self {
        let overrides = rules.iter().map(|(files, kind, level)| PathOverride {
            files: PathGlobs::compile(vec![files.to_string()]).unwrap(),
            levels: Arc::new(LevelTable {
                rules: BTreeMap::from([(kind.code().to_owned(), *level)]),
                ..LevelTable::default()
            }),
        });
        let lints = PathLints::new(
            "".into(),
            "".into(),
            PathGlobs::default(),
            overrides.collect(),
        );
        let config = DiagnosticsConfig::builder(
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
        .path_lints(lints)
        .new(self.db.db());
        self.db.db_mut().set_diagnostics_config(config);
        self
    }

    /// The findings of [`compilation_diagnostics`] of one of `kinds`, as
    /// [`findings`] writes them.
    pub(crate) fn found(&self, kinds: &[DiagnosticKind]) -> Vec<String> {
        let all = compilation_diagnostics(self.db.db());
        findings(all.iter().filter(|d| kinds.contains(&d.diagnostic.kind)))
    }

    /// Every finding of [`compilation_diagnostics`].
    pub(crate) fn all_found(&self) -> Vec<String> {
        findings(&*compilation_diagnostics(self.db.db()))
    }
}

/// The javac options of a project by who compiles with them.
#[derive(Default)]
pub(crate) struct Options {
    modules: BTreeMap<SmolStr, Arc<JavacOptions>>,
    compilations: BTreeMap<CompilationId, Arc<JavacOptions>>,
    default: Arc<JavacOptions>,
    processor_archives: Vec<JarEntry>,
    unpinned: Vec<&'static str>,
}

impl Options {
    /// The options of the files no other options are for.
    pub(crate) fn every(mut self, args: &[&str]) -> Self {
        self.default = Arc::new(javac(args));
        self
    }

    /// [`Self::every`] for options already parsed.
    pub(crate) fn parsed(mut self, options: JavacOptions) -> Self {
        self.default = Arc::new(options);
        self
    }

    pub(crate) fn module(mut self, module: &str, args: &[&str]) -> Self {
        self.modules
            .insert(SmolStr::new(module), Arc::new(javac(args)));
        self
    }

    pub(crate) fn compilation(mut self, name: &str, args: &[&str]) -> Self {
        self.compilations
            .insert(compilation_id(name), Arc::new(javac(args)));
        self
    }

    /// The archives of every processor path.
    pub(crate) fn processors(mut self, archives: &[JarEntry]) -> Self {
        self.processor_archives = archives.to_vec();
        self
    }

    /// The modules whose build doesn't say which JDK compiles them.
    pub(crate) fn unpinned(mut self, modules: &[&'static str]) -> Self {
        self.unpinned = modules.to_vec();
        self
    }
}

pub(crate) fn javac(args: &[&str]) -> JavacOptions {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    JavacOptions::parse(&args)
}

/// The compilation a path such as `app/main/A.java` names.
pub(crate) fn compilation_id(path: &str) -> CompilationId {
    let mut segments = path.split('/');
    CompilationId {
        module: SmolStr::new(segments.next().unwrap()),
        name: SmolStr::new(segments.next().unwrap()),
    }
}

/// A compilation that reads `archives` in order and no other.
pub(crate) fn reading(archives: &[&JarEntry]) -> Compilation {
    let archives: Vec<PathBuf> = archives.iter().map(|entry| entry.path.clone()).collect();
    Compilation {
        archives: Some(archives.into()),
        ..Compilation::default()
    }
}

/// Java `java`, compiled by the javac of JDK `compiler`.
pub(crate) fn java(java: u8, compiler: u8) -> TargetVersions {
    TargetVersions {
        java: JavaVersion(java),
        java_compiler: JavaVersion(compiler),
        ..TargetVersions::default()
    }
}

/// Java `release` by `--release`, compiled by javac 25.
pub(crate) fn release(release: u8) -> TargetVersions {
    TargetVersions {
        java_release: true,
        ..java(release, 25)
    }
}

/// A captured diagnostic of the build's javac with no position, which
/// `processor` raised in the compilation of `module`.
pub(crate) fn captured(
    module: Option<&str>,
    key: &str,
    processor: Option<&str>,
) -> ExternalDiagnostic {
    ExternalDiagnostic {
        producer: vlie_salsa::Producer::BuildJavac {
            processor: processor.map(SmolStr::new),
        },
        key: SmolStr::new(key),
        error: key.starts_with("compiler.err."),
        position: None,
        module: module.map(SmolStr::new),
        message: SmolStr::new("said"),
        provenance: SmolStr::new("noon"),
    }
}

/// Each of `found` as `module: Kind(argument, argument)`, with no `module:`
/// where it has no module.
pub(crate) fn findings<'a>(
    found: impl IntoIterator<Item = &'a CompilationDiagnostic>,
) -> Vec<String> {
    found
        .into_iter()
        .map(|finding| {
            let owner = finding.module.iter().map(|module| format!("{module}: "));
            let owner: String = owner.collect();
            format!("{owner}{}", described(&finding.diagnostic))
        })
        .collect()
}

/// `diagnostic` as `Kind(argument, argument)`.
pub(crate) fn described(diagnostic: &Diagnostic) -> String {
    format!("{:?}({})", diagnostic.kind, diagnostic.args.join(", "))
}

pub(crate) fn names(names: &[&str]) -> Vec<SmolStr> {
    names.iter().map(SmolStr::new).collect()
}
