// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Runs the one check that reports a code over small Kotlin sources, whose
//! `«...»` brackets name the ranges it must report.

use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;
use rowan::{TextRange, TextSize};
use vlie_analysis_hir_context::{HirCheck, HirFileCheck, run_hir_checks};
use vlie_analysis_hir_kotlin::hir::{body_checks, file_checks};
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::positioning::significant_range;
use vlie_parse_queries::queries::full_cst;
use vlie_salsa::{
    Compilation, CompilationId, FileCompilations, FileId, KotlincOptions, SourceFile, TestDb,
};

/// What `kotlin.RequiresOptIn` and `kotlin.OptIn` declare.
pub const OPT_IN: &str = "\
package kotlin
annotation class RequiresOptIn(val message: String = \"\", val level: Level = Level.ERROR) {
    enum class Level { WARNING, ERROR }
}
annotation class Experimental(val level: Level = Level.ERROR) {
    enum class Level { WARNING, ERROR }
}
annotation class OptIn(vararg val markerClass: kotlin.reflect.KClass<*>)
annotation class UseExperimental(vararg val markerClass: kotlin.reflect.KClass<*>)
";

/// The scope functions of the standard library the sources here call.
pub const SCOPE_FUNCTIONS: &str = "\
package kotlin
inline fun <T, R> with(receiver: T, block: T.() -> R): R = receiver.block()
inline fun <R> run(block: () -> R): R = block()
inline fun <T, R> T.let(block: (T) -> R): R = block(this)
inline fun <T> T.apply(block: T.() -> Unit): T { block(); return this }
";

/// `marked` without its brackets, and the ranges they held in that text, in
/// the order they close.
pub fn unmark(marked: &str) -> (String, Vec<TextRange>) {
    let (mut text, mut open, mut ranges) = (String::new(), Vec::new(), Vec::new());
    for c in marked.chars() {
        let here = TextSize::of(text.as_str());
        match c {
            '«' => open.push(here),
            '»' => ranges.push(TextRange::new(open.pop().expect("an open bracket"), here)),
            _ => text.push(c),
        }
    }
    assert!(open.is_empty(), "every bracket closes: {marked}");
    ranges.sort_by_key(|range| (range.start(), range.end()));
    (text, ranges)
}

/// The queries a [`Project`] logs, when it was asked to.
pub type Logs = Arc<Mutex<Option<Vec<String>>>>;

/// A workspace whose last file is the one under test.
pub struct Project {
    pub db: TestDb,
    pub file: SourceFile,
    files: Vec<FileId>,
    sources: Vec<SourceFile>,
    marked: String,
}

impl Project {
    /// The Kotlin files `libraries`, and `marked` as the file under test.
    pub fn new(libraries: &[&str], marked: &str) -> Self {
        Self::in_db(TestDb::new(), libraries, "src/Use.kt", marked)
    }

    /// As [`Self::new`], with `marked` as a Kotlin script.
    pub fn script(libraries: &[&str], marked: &str) -> Self {
        Self::in_db(TestDb::new(), libraries, "src/Use.kts", marked)
    }

    /// As [`Self::new`], with a log of each query Salsa executes.
    pub fn logged(libraries: &[&str], marked: &str) -> (Self, Logs) {
        let logs = Logs::default();
        let db = TestDb::with_logs(Arc::clone(&logs));
        (Self::in_db(db, libraries, "src/Use.kt", marked), logs)
    }

    /// As [`Self::new`], in the database `db`.
    pub fn in_db(mut db: TestDb, libraries: &[&str], path: &str, marked: &str) -> Self {
        let (mut files, mut sources) = (Vec::new(), Vec::new());
        for library in libraries {
            let (source, id) = db.add_kotlin(library);
            files.push(id);
            sources.push(source);
        }
        let (text, _) = unmark(marked);
        let language = if path.ends_with(".kts") {
            Language::KotlinScript
        } else {
            Language::Kotlin
        };
        let (file, id) = db.add_file_at(path, &text, language);
        files.push(id);
        db.seal_workspace();
        Self {
            db,
            file,
            files,
            sources,
            marked: marked.to_owned(),
        }
    }

    /// A database built by hand, and the file under test in it.
    pub fn over(db: TestDb, file: SourceFile) -> Self {
        Self {
            db,
            file,
            files: Vec::new(),
            sources: Vec::new(),
            marked: String::new(),
        }
    }

    /// Compile every file with the kotlinc options `args`.
    pub fn options(mut self, args: &[&str]) -> Self {
        self.set_options(args);
        self
    }

    /// As [`Self::options`], on a workspace already checked.
    pub fn set_options(&mut self, args: &[&str]) {
        let id = CompilationId {
            module: "app".into(),
            name: "main".into(),
        };
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        let compilation = Compilation {
            kotlinc: Some(Arc::new(KotlincOptions::parse(&args))),
            ..Compilation::default()
        };
        let input = FileCompilations::new(
            self.db.db(),
            self.files.iter().map(|&file| (file, id.clone())).collect(),
            BTreeMap::from([(id, compilation)]),
        );
        self.db.db_mut().set_file_compilations(input);
    }

    /// Replace the file under test.
    pub fn edit(&mut self, marked: &str) {
        self.db.set_file_text(self.file, &unmark(marked).0);
        self.marked = marked.to_owned();
    }

    /// Replace the library file at `index`.
    pub fn edit_library(&mut self, index: usize, text: &str) {
        self.db.set_file_text(self.sources[index], text);
    }

    /// The library file at `index`.
    pub fn library(&self, index: usize) -> SourceFile {
        self.sources[index]
    }

    /// What the check that reports `kind` finds in the file under test.
    pub fn findings(&self, kind: DiagnosticKind) -> Vec<Diagnostic> {
        self.findings_in(self.file, kind)
    }

    /// What the check that reports `kind` finds in `file`, each range on its
    /// significant tokens: a node holds the trivia before it, which the
    /// diagnostic layer trims from every range it is given.
    pub fn findings_in(&self, file: SourceFile, kind: DiagnosticKind) -> Vec<Diagnostic> {
        let bodies: Vec<&dyn HirCheck> = body_checks()
            .iter()
            .copied()
            .filter(|check| check.codes().contains(&kind))
            .collect();
        let files: Vec<&dyn HirFileCheck> = file_checks()
            .iter()
            .copied()
            .filter(|check| check.codes().contains(&kind))
            .collect();
        assert_eq!(bodies.len() + files.len(), 1, "one check reports {kind:?}");
        let root = full_cst(self.db.db(), file).cst();
        run_hir_checks(self.db.db(), file, &bodies, &files)
            .iter()
            .filter(|diagnostic| diagnostic.kind == kind)
            .cloned()
            .map(|mut diagnostic| {
                diagnostic.range = significant_range(&root, diagnostic.range);
                diagnostic
            })
            .collect()
    }

    /// Assert that the check of `kind` reports the bracketed ranges and no
    /// others, and give the message arguments of each.
    #[track_caller]
    pub fn expect(&self, kind: DiagnosticKind) -> Vec<Vec<String>> {
        let (text, expected) = unmark(&self.marked);
        let mut found = self.findings(kind);
        // The order is that of the bodies, which composition sorts.
        found.sort_by_key(|d| (d.range.start(), d.range.end()));
        let texts = |ranges: &[TextRange]| -> Vec<(TextRange, String)> {
            ranges.iter().map(|&r| (r, text[r].to_owned())).collect()
        };
        let ranges: Vec<TextRange> = found.iter().map(|d| d.range).collect();
        assert_eq!(texts(&ranges), texts(&expected), "source:\n{}", self.marked);
        found
            .iter()
            .map(|d| d.args.iter().map(ToString::to_string).collect())
            .collect()
    }
}

/// How often `logs` holds an execution of the query `name` since it was last
/// asked. Starts the log when it holds none yet.
pub fn executions(logs: &Logs, name: &str) -> usize {
    let events = logs.lock().replace(Vec::new()).unwrap_or_default();
    let query = format!("{name}(");
    events.iter().filter(|event| event.contains(&query)).count()
}
