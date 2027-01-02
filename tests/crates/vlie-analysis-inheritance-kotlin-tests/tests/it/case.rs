// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One check over a few small source files, with the expected ranges marked
//! in the checked file.

use std::collections::BTreeMap;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_analysis_hir_context::{HirFileCheck, run_hir_checks};
use vlie_analysis_semantic_context::semantic::{SemanticCheck, run_semantic_checks};
use vlie_analysis_symbols::trim_ranges;
use vlie_core::{KotlinCompilerVersion, KotlinVersion, TargetVersions};
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{
    ClasspathInput, JarEntry, Language, LanguageVersions, ModuleAssignments, SourceFile, TestDb,
};
use vlie_test_mocks::MemoryArchiveSource;

/// What a check reports: the kind, the start and end offsets and the message
/// arguments.
pub type Report = (DiagnosticKind, u32, u32, Vec<String>);

/// The checked Kotlin file and the files beside it.
pub struct Case {
    text: String,
    marks: Vec<(u32, u32)>,
    beside: Vec<(String, Language)>,
    modules: Option<Vec<Option<&'static str>>>,
    compiler: Option<KotlinCompilerVersion>,
    language: Option<KotlinVersion>,
    library: bool,
}

/// Installs the compiled test library's original archive bytes in memory.
pub fn install_library(db: &mut TestDb) -> JarEntry {
    let mut archives = MemoryArchiveSource::new();
    let library = archives.zip(
        "mock/kotlin-supertypes.jar",
        include_bytes!("../fixtures/kotlin-supertypes.jar").as_slice(),
    );
    archives.install(db.db_mut());
    library
}

/// Puts the already installed library on the class path, or takes it off.
pub fn set_library(db: &mut TestDb, library: Option<&JarEntry>) {
    let jars: Arc<[JarEntry]> = library.cloned().into_iter().collect::<Vec<_>>().into();
    let classpath = ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
}

/// A case that checks `source`. Each pair of `«` and `»` in it marks the range
/// of one expected diagnostic.
pub fn kotlin(source: &str) -> Case {
    let (text, marks) = unmark(source);
    Case {
        text,
        marks,
        beside: Vec::new(),
        modules: None,
        compiler: None,
        language: None,
        library: false,
    }
}

/// `source` without its marks, and the ranges they enclose in source order,
/// an inner one before the one around it.
pub fn unmark(source: &str) -> (String, Vec<(u32, u32)>) {
    let mut text = String::new();
    let mut open = Vec::new();
    let mut marks = Vec::new();
    for c in source.chars() {
        let at = u32::try_from(text.len()).unwrap();
        match c {
            '«' => open.push(at),
            '»' => marks.push((open.pop().expect("an open mark"), at)),
            _ => text.push(c),
        }
    }
    assert!(open.is_empty(), "an unclosed mark in: {source}");
    marks.sort_by_key(|&(start, _)| start);
    (text, marks)
}

impl Case {
    /// Adds another Kotlin file.
    pub fn and_kotlin(mut self, source: &str) -> Self {
        self.beside.push((source.to_owned(), Language::Kotlin));
        self
    }

    /// Adds a Java file.
    pub fn and_java(mut self, source: &str) -> Self {
        self.beside.push((source.to_owned(), Language::Java));
        self
    }

    /// Assigns the files to build modules, the checked file first.
    pub fn in_modules(mut self, modules: &[Option<&'static str>]) -> Self {
        self.modules = Some(modules.to_vec());
        self
    }

    /// States the kotlinc release that compiles the files.
    pub fn compiled_by(mut self, major: u8, minor: u8, patch: u16) -> Self {
        self.compiler = Some(KotlinCompilerVersion::new(major, minor, patch));
        self
    }

    /// States the language version of the files.
    pub fn in_language(mut self, version: KotlinVersion) -> Self {
        self.language = Some(version);
        self
    }

    /// Puts the library on the class path.
    pub fn with_library(mut self) -> Self {
        self.library = true;
        self
    }

    /// The database with every file, and the checked file.
    pub fn open(&self) -> (TestDb, SourceFile) {
        let mut db = TestDb::new();
        let (checked, id) = db.add_kotlin(&self.text);
        let mut ids = vec![id];
        for (source, language) in &self.beside {
            ids.push(db.add_file_lang(source, *language).1);
        }
        db.seal_workspace();
        if self.library {
            let library = install_library(&mut db);
            set_library(&mut db, Some(&library));
        }
        if let Some(modules) = &self.modules {
            let by_file = ids
                .iter()
                .zip(modules)
                .filter_map(|(&id, module)| Some((id, SmolStr::new((*module)?))))
                .collect();
            let assignments = ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
            db.db_mut().set_module_assignments(assignments);
        }
        if self.compiler.is_some() || self.language.is_some() {
            let default = TargetVersions::default();
            let targets = TargetVersions {
                kotlin_compiler: self.compiler,
                kotlin: self.language.unwrap_or(default.kotlin),
                ..default
            };
            let versions = LanguageVersions::new(db.db(), BTreeMap::new(), targets);
            db.db_mut().set_language_versions(versions);
        }
        (db, checked)
    }

    /// Asserts that `check` reports exactly `expected` in the checked file,
    /// each with its arguments at the mark in the same place of the source.
    #[track_caller]
    pub fn reports<'a>(
        &self,
        check: impl SemanticCheck + 'static,
        expected: impl IntoIterator<Item = (DiagnosticKind, &'a [&'a str])>,
    ) {
        let (db, file) = self.open();
        self.assert_reports(&reported(&db, file, check), expected);
    }

    #[track_caller]
    fn assert_reports<'a>(
        &self,
        actual: &[Report],
        expected: impl IntoIterator<Item = (DiagnosticKind, &'a [&'a str])>,
    ) {
        let expected: Vec<_> = expected.into_iter().collect();
        assert_eq!(
            expected.len(),
            self.marks.len(),
            "a mark for each expectation in:\n{}",
            self.text
        );
        let mut expected: Vec<Report> = expected
            .into_iter()
            .zip(&self.marks)
            .map(|((kind, args), &(start, end))| {
                let args = args.iter().map(|arg| (*arg).to_owned()).collect();
                (kind, start, end, args)
            })
            .collect();
        sort(&mut expected);
        assert_eq!(actual, expected.as_slice(), "in:\n{}", self.text);
    }

    /// Asserts that `check` reports `kind` at every mark, with the text it
    /// marks as the only argument.
    #[track_caller]
    pub fn reports_marked(&self, check: impl SemanticCheck + 'static, kind: DiagnosticKind) {
        let marked: Vec<[&str; 1]> = self
            .marks
            .iter()
            .map(|&(start, end)| [&self.text[start as usize..end as usize]])
            .collect();
        self.reports(check, marked.iter().map(|args| (kind, &args[..])));
    }

    /// Asserts that `check` reports nothing in the checked file.
    #[track_caller]
    pub fn is_clean(&self, check: impl SemanticCheck + 'static) {
        self.reports(check, []);
    }

    /// Asserts the marked diagnostics of one public file-level HIR check.
    #[track_caller]
    pub fn reports_hir<'a>(
        &self,
        check: &dyn HirFileCheck,
        expected: impl IntoIterator<Item = (DiagnosticKind, &'a [&'a str])>,
    ) {
        let (db, file) = self.open();
        self.assert_reports(&reported_hir(&db, file, check), expected);
    }

    #[track_caller]
    pub fn reports_hir_marked(&self, check: &dyn HirFileCheck, kind: DiagnosticKind) {
        let (db, file) = self.open();
        let marked: Vec<[&str; 1]> = self
            .marks
            .iter()
            .map(|&(start, end)| [&self.text[start as usize..end as usize]])
            .collect();
        self.assert_reports(
            &reported_hir(&db, file, check),
            marked.iter().map(|args| (kind, &args[..])),
        );
    }

    /// Asserts that one file-level HIR check reports nothing.
    #[track_caller]
    pub fn is_hir_clean(&self, check: &dyn HirFileCheck) {
        let (db, file) = self.open();
        self.assert_reports(&reported_hir(&db, file, check), []);
    }
}

/// What `check` reports in `file`, in source order.
pub fn reported(db: &TestDb, file: SourceFile, check: impl SemanticCheck + 'static) -> Vec<Report> {
    reports_from_diagnostics(
        db,
        file,
        run_semantic_checks(db.db(), file, &[Box::new(check)]).to_vec(),
    )
}

/// What a file-level HIR check reports through its public driver.
pub fn reported_hir(db: &TestDb, file: SourceFile, check: &dyn HirFileCheck) -> Vec<Report> {
    reports_from_diagnostics(
        db,
        file,
        run_hir_checks(db.db(), file, &[], &[check]).to_vec(),
    )
}

fn reports_from_diagnostics(
    db: &TestDb,
    file: SourceFile,
    mut diagnostics: Vec<vlie_diagnostics::Diagnostic>,
) -> Vec<Report> {
    // A node holds the trivia before it, which the pipeline takes off.
    trim_ranges(db.db(), file, &mut diagnostics, 0);
    let mut reports: Vec<Report> = diagnostics
        .iter()
        .map(|d| {
            let args = d.args.iter().map(ToString::to_string).collect();
            (d.kind, d.range.start().into(), d.range.end().into(), args)
        })
        .collect();
    sort(&mut reports);
    reports
}

fn sort(reports: &mut [Report]) {
    reports.sort_by(|a, b| {
        let key = |r: &Report| (r.1, r.2, r.0.code(), r.3.clone());
        key(a).cmp(&key(b))
    });
}
