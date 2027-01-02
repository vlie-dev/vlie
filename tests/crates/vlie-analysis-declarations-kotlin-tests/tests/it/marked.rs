// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runs one semantic check on a source whose expected reports are marked in it.
//!
//! A source marks each range a report covers with `«` and `»`, which the
//! fixture takes out before it analyzes the text. The expected reports are
//! listed in the order the marks open; two reports of one range nest.

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, run_semantic_checks};
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_parse_queries::positioning::significant_range;
use vlie_salsa::{
    ClasspathInput, Compilation, CompilationId, FileCompilations, JarEntry, KotlincOptions,
    SourceFile, TestDb,
};

/// The kind and the arguments of a report.
pub type Expected<'a> = (DiagnosticKind, &'a [&'a str]);

/// A report: its range in bytes, its kind and its arguments.
type Report = (usize, usize, DiagnosticKind, Vec<String>);

/// One check, and the files and compiler flags it runs with.
#[derive(Clone)]
pub struct Fixture {
    check: fn() -> Box<dyn SemanticCheck>,
    others: Vec<(&'static str, &'static str)>,
    /// Files of a module of their own, which shows no `internal` name here.
    apart: Vec<(&'static str, &'static str)>,
    flags: Vec<String>,
    path: &'static str,
    malformed: bool,
    archives: vlie_test_mocks::MemoryArchiveSource,
    jars: Vec<JarEntry>,
}

impl Fixture {
    pub fn new(check: fn() -> Box<dyn SemanticCheck>) -> Self {
        Self {
            check,
            others: Vec::new(),
            apart: Vec::new(),
            flags: Vec::new(),
            path: "Main.kt",
            malformed: false,
            archives: vlie_test_mocks::MemoryArchiveSource::new(),
            jars: Vec::new(),
        }
    }

    /// Add a file to the module of the source. Its extension is its language.
    pub fn with(mut self, path: &'static str, text: &'static str) -> Self {
        self.others.push((path, text));
        self
    }

    /// Add a file of another module.
    pub fn with_apart(mut self, path: &'static str, text: &'static str) -> Self {
        self.apart.push((path, text));
        self
    }

    pub fn archive(mut self, path: &'static str, bytes: &'static [u8]) -> Self {
        self.jars.push(self.archives.zip(path, bytes));
        self
    }

    pub fn archive_class(mut self, path: &'static str, bytes: &'static [u8], class: &str) -> Self {
        use std::io::{Cursor, Read};
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut class_bytes = Vec::new();
        zip.by_name(class)
            .unwrap()
            .read_to_end(&mut class_bytes)
            .unwrap();
        self.jars.push(
            self.archives
                .directory(path, [(class.to_owned(), class_bytes)]),
        );
        self
    }

    /// Compile the source with the `kotlinc` option `flag`.
    pub fn flag(mut self, flag: &str) -> Self {
        self.flags.push(flag.to_string());
        self
    }

    /// Read the source as a script.
    pub fn script(mut self) -> Self {
        self.path = "main.kts";
        self
    }

    /// Accept syntax errors in the source, which another fixture rejects.
    pub fn malformed(mut self) -> Self {
        self.malformed = true;
        self
    }

    /// Assert that `marked` gives exactly `expected`, each at its mark.
    #[track_caller]
    pub fn reports(&self, marked: &str, expected: &[Expected<'_>]) {
        let (text, ranges) = unmark(marked);
        assert_eq!(
            ranges.len(),
            expected.len(),
            "one expected report for each mark in:\n{marked}"
        );
        let expected: Vec<Report> = ranges
            .into_iter()
            .zip(expected)
            .map(|((start, end), (kind, args))| {
                let args = args.iter().map(|arg| arg.to_string()).collect();
                (start, end, *kind, args)
            })
            .collect();
        let found = self.run(&text);
        assert_eq!(
            written(&text, &found),
            written(&text, &expected),
            "reports (left) of:\n{marked}"
        );
        assert_eq!(found, expected, "report ranges of:\n{marked}");
    }

    /// Assert that `source` gives no report.
    #[track_caller]
    pub fn silent(&self, source: &str) {
        self.reports(source, &[]);
    }

    /// Each report on `text`: its line, from 0, its kind and the text it covers.
    /// This is for a table of sources that share a file, a line each.
    pub fn kinds<'t>(&self, text: &'t str) -> Vec<(usize, DiagnosticKind, &'t str)> {
        let mut line = 0;
        let mut read = 0;
        self.run(text)
            .into_iter()
            .map(|(start, end, kind, _)| {
                line += text[read..start].matches('\n').count();
                read = start;
                (line, kind, &text[start..end])
            })
            .collect()
    }

    fn run(&self, text: &str) -> Vec<Report> {
        let mut db = TestDb::new();
        let (file, id) = db.add_file_at(self.path, text, language(self.path));
        let module = |name: &str| CompilationId {
            module: name.into(),
            name: "main".into(),
        };
        let mut by_file = BTreeMap::from([(id, module("own"))]);
        let listed = self.others.iter().map(|other| (other, "own"));
        for (&(path, text), name) in listed.chain(self.apart.iter().map(|other| (other, "apart"))) {
            let (_, id) = db.add_file_at(path, text, language(path));
            by_file.insert(id, module(name));
        }
        db.seal_workspace();
        if !self.jars.is_empty() {
            self.archives.install(db.db_mut());
            let classpath = ClasspathInput::new(db.db(), self.jars.clone().into());
            db.db_mut().set_classpath(classpath);
        }
        let own = Compilation {
            kotlinc: Some(Arc::new(KotlincOptions::parse(&self.flags))),
            ..Compilation::default()
        };
        let compilations = BTreeMap::from([
            (module("own"), own),
            (module("apart"), Compilation::default()),
        ]);
        let compilations = FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(compilations);
        if !self.malformed {
            let errors = vlie_parse_queries::queries::full_cst(db.db(), file).errors;
            assert!(errors.is_empty(), "syntax errors {errors:?} in:\n{text}");
        }
        reports_of(&db, file, (self.check)())
    }
}

/// The reports `check` gives on `file`, in source order. A range leaves out
/// the whitespace and the comments at its ends, as the one a user sees does.
pub fn reports_of(db: &TestDb, file: SourceFile, check: Box<dyn SemanticCheck>) -> Vec<Report> {
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let mut found: Vec<Report> = run_semantic_checks(db.db(), file, &[check])
        .iter()
        .map(|d| {
            let args = d.args.iter().map(ToString::to_string).collect();
            let range = significant_range(&root, d.range);
            (
                usize::from(range.start()),
                usize::from(range.end()),
                d.kind,
                args,
            )
        })
        .collect();
    found.sort_by_key(|&(start, end, ..)| (start, std::cmp::Reverse(end)));
    found
}

/// Each report with the text it covers, which a failure shows.
fn written(text: &str, reports: &[Report]) -> Vec<String> {
    reports
        .iter()
        .map(|(start, end, kind, args)| {
            let line = text[..*start].matches('\n').count() + 1;
            format!("{line}: {:?} {kind:?} {args:?}", &text[*start..*end])
        })
        .collect()
}

/// `marked` without its marks, and the range of each in the order they open.
fn unmark(marked: &str) -> (String, Vec<(usize, usize)>) {
    let mut text = String::with_capacity(marked.len());
    let mut ranges = Vec::new();
    let mut open = Vec::new();
    for c in marked.chars() {
        match c {
            '«' => {
                open.push(ranges.len());
                ranges.push((text.len(), text.len()));
            }
            '»' => {
                let index: usize = open.pop().expect("a mark to close");
                ranges[index].1 = text.len();
            }
            _ => text.push(c),
        }
    }
    assert!(open.is_empty(), "an open mark in:\n{marked}");
    (text, ranges)
}

fn language(path: &str) -> Language {
    match path.rsplit('.').next() {
        Some("java") => Language::Java,
        Some("kts") => Language::KotlinScript,
        _ => Language::Kotlin,
    }
}
