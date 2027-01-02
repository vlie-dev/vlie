// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks that record what the driver does with them, and the contexts they
//! are given.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_analysis_hir_context::{HirCheck, HirContext, HirFileCheck, HirFileContext, HirVisitor};
use vlie_analysis_semantic_context::semantic::SemanticContext;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId, HirNode, file_functions, function_body};
use vlie_inference_bodies::inference;
use vlie_salsa::{SourceFile, TestDb};

/// A configurable diagnostic that is off unless the configuration names it.
pub const OFF: DiagnosticKind = DiagnosticKind::DivisionByConstantZero;
/// A compiler error, which no configuration turns off.
pub const FIXED: DiagnosticKind = DiagnosticKind::KTypeMismatch;

/// A workspace with the one file `source`.
pub fn single(language: Language, source: &str) -> (TestDb, SourceFile) {
    let mut db = TestDb::new();
    let path = match language {
        Language::Java => "A.java",
        Language::KotlinScript => "a.main.kts",
        _ => "a.kt",
    };
    let (file, _) = db.add_file_at(path, source, language);
    db.seal_workspace();
    (db, file)
}

/// Turns on each diagnostic in `kinds` at its default level.
pub fn enable(db: &mut TestDb, kinds: &[DiagnosticKind]) {
    let levels = kinds
        .iter()
        .map(|kind| (kind.code().to_string(), kind.default_severity()))
        .collect();
    configure(db, levels, true);
}

/// Turns off every diagnostic a configuration can turn off.
pub fn disable_lints(db: &mut TestDb) {
    configure(db, Default::default(), false);
}

fn configure(
    db: &mut TestDb,
    levels: std::collections::BTreeMap<String, vlie_diagnostics::Severity>,
    lints: bool,
) {
    let config = vlie_salsa::DiagnosticsConfig::new(
        db.db(),
        Default::default(),
        Default::default(),
        levels,
        Default::default(),
        lints,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
}

/// Runs `read` on the context of the `index`-th body of `file`.
pub fn in_body<R>(
    db: &TestDb,
    file: SourceFile,
    index: usize,
    read: impl FnOnce(&HirContext<'_, '_>) -> R,
) -> R {
    let db = db.db();
    let func = file_functions(db, file)[index];
    let body = function_body(db, func);
    let inferred = inference(db, func);
    let shared = HirFileContext::new(db, file);
    let cx = HirContext::new(
        db,
        func,
        &shared,
        &body,
        &inferred,
        HirContext::cached_graph,
    );
    read(&cx)
}

/// The code in `range` of the file under analysis, without the white space
/// before it, which the syntax tree keeps with the node it precedes.
pub fn text<'db>(cx: &HirContext<'_, 'db>, range: rowan::TextRange) -> &'db str {
    cx.file().content(cx.db())[range].trim_start()
}

/// The one expression of the body written as `written`.
#[track_caller]
pub fn expr<'db>(cx: &HirContext<'_, 'db>, written: &str) -> ExprId<'db> {
    let found: Vec<ExprId<'db>> = cx
        .source_map()
        .expr_source_entries()
        .map(|(id, _)| id)
        .filter(|&id| cx.expr_range(id).is_some_and(|r| text(cx, r) == written))
        .collect();
    assert_eq!(found.len(), 1, "expressions written {written}");
    found[0]
}

/// What the checks of one run saw, in order.
pub type Log = Arc<Mutex<Vec<String>>>;

/// The entries of `log`, which it empties.
pub fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.lock())
}

/// When a recording check reports its diagnostic at each literal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Report {
    Never,
    OnEnter,
    OnExit,
    AtTheEnd,
}

/// A check that logs every call on literals, names itself `name` and reports
/// `kind` at each literal it visits.
#[derive(Clone)]
pub struct Recorder {
    pub name: &'static str,
    pub codes: &'static [DiagnosticKind],
    pub log: Log,
    pub report: Report,
    pub kind: DiagnosticKind,
}

impl Recorder {
    /// A check named `name` that reports nothing of its `codes`.
    pub fn new(name: &'static str, codes: &'static [DiagnosticKind], log: &Log) -> Self {
        Self {
            name,
            codes,
            log: log.clone(),
            report: Report::Never,
            kind: codes[0],
        }
    }

    pub fn reporting(self, report: Report) -> Self {
        Self { report, ..self }
    }

    fn log(&self, event: &str, subject: &str) {
        let name = self.name;
        self.log.lock().push(format!("{name} {event} {subject}"));
    }
}

impl HirCheck for Recorder {
    fn name(&self) -> &'static str {
        self.name
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        self.codes
    }

    fn visitor(&self) -> Box<dyn HirVisitor> {
        self.log("starts", "a body");
        Box::new(Recording {
            check: self.clone(),
            literals: Vec::new(),
        })
    }
}

struct Recording {
    check: Recorder,
    literals: Vec<rowan::TextRange>,
}

impl Recording {
    fn visit(
        &mut self,
        event: &str,
        at: Report,
        node: HirNode<'_>,
        cx: &HirContext<'_, '_>,
        out: &mut Vec<Diagnostic>,
    ) {
        let Some(range) = literal(node, cx) else {
            return;
        };
        self.check.log(event, text(cx, range));
        if self.check.report == at {
            out.push(Diagnostic::new(self.check.kind, range));
        }
        if at == Report::OnEnter {
            self.literals.push(range);
        }
    }
}

/// The range of `node` when it is a literal the source writes.
fn literal(node: HirNode<'_>, cx: &HirContext<'_, '_>) -> Option<rowan::TextRange> {
    let id = node.as_expr()?;
    // The identifier belongs to the body of `cx`, whose arena holds it.
    let (id, expr) = cx
        .body()
        .exprs
        .iter()
        .find(|(other, _)| other.into_raw() == id.into_raw())?;
    matches!(expr, Expr::Literal(_)).then(|| cx.expr_range(id))?
}

impl HirVisitor for Recording {
    fn enter<'db>(
        &mut self,
        node: HirNode<'db>,
        cx: &HirContext<'_, 'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit("enters", Report::OnEnter, node, cx, out);
    }

    fn exit<'db>(
        &mut self,
        node: HirNode<'db>,
        cx: &HirContext<'_, 'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit("leaves", Report::OnExit, node, cx, out);
    }

    fn finish(&mut self, _cx: &HirContext<'_, '_>, out: &mut Vec<Diagnostic>) {
        self.check.log("finishes", "a body");
        if self.check.report == Report::AtTheEnd {
            let kind = self.check.kind;
            out.extend(self.literals.iter().map(|&at| Diagnostic::new(kind, at)));
        }
    }
}

/// A file check that logs its run and reports `kind` at each text of `at`.
pub struct FileRecorder {
    pub name: &'static str,
    pub codes: &'static [DiagnosticKind],
    pub log: Log,
    pub kind: DiagnosticKind,
    pub at: &'static [&'static str],
}

impl FileRecorder {
    /// A check named `name` that reports nothing of its `codes`.
    pub fn new(name: &'static str, codes: &'static [DiagnosticKind], log: &Log) -> Self {
        Self {
            name,
            codes,
            log: log.clone(),
            kind: codes[0],
            at: &[],
        }
    }
}

impl HirFileCheck for FileRecorder {
    fn name(&self) -> &'static str {
        self.name
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        self.codes
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        let entry = format!("{} checks {:?}", self.name, cx.language());
        self.log.lock().push(entry);
        let source = cx.file().content(cx.db());
        out.extend(self.at.iter().map(|text| {
            let start = source.find(text).expect("the text is in the file");
            let start = rowan::TextSize::of(&source[..start]);
            let range = rowan::TextRange::at(start, rowan::TextSize::of(*text));
            Diagnostic::new(self.kind, range)
        }));
    }
}
