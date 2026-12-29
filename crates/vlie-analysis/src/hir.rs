// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR analysis — the tier that reads the **typed** model.
//!
//! Where [syntax analysis](../../vlie_parser/analysis) runs structural rules on
//! the raw CST and [semantic analysis](super::semantic) needs the declaration
//! model, HIR analysis needs an expression's inferred type, a call's resolution,
//! the enclosing scope, and the CFG block. Type-compatibility, nullability, and
//! call-application diagnostics live here.
//!
//! This is **Layer 2** of the two-layer framework
//! (`project/specs/SPC-0640-analysis-framework.md`): the
//! model builders ([`function_body`], [`inference`]) run first and record facts;
//! this pass reads the finished, immutable model through the [`HirContext`]
//! façade and produces diagnostics. One non-recursive, multiplexed walk
//! ([`vlie_hir::walk_body`]) drives every registered [`HirCheck`]; the pass is a
//! Salsa query ([`hir_diagnostics`]) so its diagnostics are memoized and
//! recomputed only when the model parts it reads change. Individual checks are
//! not separate queries — multiplexing keeps the walk single while the query
//! around it is the cache boundary.
//!
//! A check here reads only the finished [`InferenceResult`], never the
//! inference walk's own tables, and runs only on a file where the
//! configuration enables a diagnostic it reports, so a check left off costs
//! no walk (ADR-0862).

mod divzero;
mod java;
mod kotlin;

use std::cell::OnceCell;
use std::sync::Arc;

use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_hir::{
    Body, BodyScopes, BodySourceMap, BodyWithSourceMap, DefId, Expr, ExprId, FunctionLoc, HirNode,
    InferenceResult, Stmt, StmtId, WalkStep, file_field_initializers, file_functions,
    function_body, walk_body,
};
use vlie_infer::inference;
use vlie_salsa::{Db, SourceFile};
use vlie_types::Type;

use crate::semantic::SemanticContext;

/// The read-only typed model for one function body, handed to every
/// [`HirVisitor`] during the walk.
///
/// Checks run **inside** the [`hir_diagnostics`] Salsa query over an already
/// computed, immutable model; every accessor here is a cheap table lookup, never
/// a re-computation. A check may not mutate the model — it can only read facts
/// and push diagnostics.
pub struct HirContext<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    file: SourceFile,
    language: Language,
    bwsm: &'a BodyWithSourceMap<'db>,
    inference: &'a InferenceResult<'db>,
    cfg: OnceCell<vlie_cfg::Cfg<'db>>,
}

impl<'a, 'db> HirContext<'a, 'db> {
    /// The Salsa database.
    pub fn db(&self) -> &'db dyn Db {
        self.db
    }

    /// The function under analysis.
    pub fn func(&self) -> FunctionLoc<'db> {
        self.func
    }

    /// The file under analysis.
    pub fn file(&self) -> SourceFile {
        self.file
    }

    /// The file's language.
    pub fn language(&self) -> Language {
        self.language
    }

    /// Whether the configuration enables `kind` on this file.
    pub fn check_enabled(&self, kind: DiagnosticKind) -> bool {
        vlie_salsa::check_enabled(self.db, self.file.file_id(self.db), kind)
    }

    /// The lowered body being walked.
    pub fn body(&self) -> &'a Body<'db> {
        &self.bwsm.body
    }

    /// The lexical scope tree lowered alongside the body.
    pub fn scopes(&self) -> &'a BodyScopes<'db> {
        &self.bwsm.scopes
    }

    /// The body's control-flow graph, built lazily on first access from the
    /// same inputs flow analysis passes to [`vlie_cfg::cfg`]. A check that
    /// never calls this adds no dependency on CFG inputs.
    pub fn cfg(&self) -> &vlie_cfg::Cfg<'db> {
        self.cfg
            .get_or_init(|| vlie_cfg::body_cfg(self.db, self.func, self.file, self.bwsm, self.inference))
    }

    /// The expression at `id`.
    pub fn expr(&self, id: ExprId<'db>) -> &'a Expr<'db> {
        &self.bwsm.body.exprs[id]
    }

    /// The statement at `id`.
    pub fn stmt(&self, id: StmtId<'db>) -> &'a Stmt<'db> {
        &self.bwsm.body.stmts[id]
    }

    /// The inferred type of an expression, or `None` when inference could not
    /// assign one (an error operand, an unresolved reference). A check that needs
    /// a confident type must treat `None` as "unknown" and skip. A Java value
    /// whose type is a capture reads as the capture's upper bound, the class
    /// and members it has (ADR-0610).
    pub fn type_of(&self, id: ExprId<'db>) -> Option<Type<'db>> {
        self.inference
            .expr_types
            .get(id)
            .map(|t| t.capture_upper_bound(self.db))
    }

    /// The resolved definition a call expression binds to, if inference resolved
    /// it.
    pub fn call_resolution(&self, id: ExprId<'db>) -> Option<DefId<'db>> {
        self.inference.call_resolutions.get(id).copied()
    }

    /// The resolved definition a path expression binds to, if any.
    pub fn path_resolution(&self, id: ExprId<'db>) -> Option<DefId<'db>> {
        self.inference.path_resolutions.get(id).copied()
    }

    /// The resolved definition a field-access expression binds to, if any.
    pub fn field_resolution(&self, id: ExprId<'db>) -> Option<DefId<'db>> {
        self.inference.field_resolutions.get(id).copied()
    }

    /// The full inference result, for checks that need a table this façade does
    /// not surface directly.
    pub fn inference(&self) -> &'a InferenceResult<'db> {
        self.inference
    }

    /// The body's source map, for a check that reads a site the lowering
    /// recorded.
    pub fn source_map(&self) -> &'a BodySourceMap<'db> {
        &self.bwsm.source_map
    }

    /// The range a diagnostic about `id` is reported at, a synthetic
    /// expression's reported at the source it stands for
    /// ([`BodySourceMap::expr_diagnostic_range`]).
    pub fn expr_diagnostic_range(&self, id: ExprId<'db>) -> rowan::TextRange {
        self.bwsm.source_map.expr_diagnostic_range(&self.bwsm.body, id)
    }

    /// The source range of an expression, if it maps back to the CST.
    pub fn expr_range(&self, id: ExprId<'db>) -> Option<rowan::TextRange> {
        self.bwsm
            .source_map
            .expr_map_back
            .get(id)
            .and_then(|p| p.as_ref())
            .map(|ptr| ptr.range)
    }

    /// The source range of a statement, if it maps back to the CST.
    pub fn stmt_range(&self, id: StmtId<'db>) -> Option<rowan::TextRange> {
        self.bwsm
            .source_map
            .stmt_map_back
            .get(id)
            .and_then(|p| p.as_ref())
            .map(|ptr| ptr.range)
    }

    /// The source range of any [`HirNode`], if it maps back to the CST.
    pub fn node_range(&self, node: HirNode<'db>) -> Option<rowan::TextRange> {
        match node {
            HirNode::Expr(id) => self.expr_range(id),
            HirNode::Stmt(id) => self.stmt_range(id),
        }
    }
}

/// Registration handle for one HIR analysis rule.
///
/// A `HirCheck` is a stateless, `'static` factory kept in the per-language
/// registry. For each function body it mints a fresh [`HirVisitor`] carrying that
/// run's state. This separation lets every rule share **one** non-recursive walk
/// of the body: the driver instantiates every applicable visitor once and
/// dispatches each node to all of them.
///
/// Implementations must be `Send + Sync` — the registry is shared across Salsa
/// snapshots. The visitor has no such bound; it lives for one walk. Future
/// user/Starlark analyses register here — this is the extension surface.
pub trait HirCheck: Send + Sync {
    /// Stable name for this check (used in test output and logs).
    fn name(&self) -> &'static str;

    /// The diagnostics this check reports, never none. They also decide
    /// whether it runs on a file: the driver makes no visitor for a check
    /// whose every code is configurable and turned off there, so it costs
    /// nothing (REQ-3915), and a check that also reports a code
    /// configuration can't turn off always runs.
    fn codes(&self) -> &'static [DiagnosticKind];

    /// Create a fresh visitor for one function body.
    fn visitor(&self) -> Box<dyn HirVisitor>;
}

/// A per-body instance of a HIR analysis rule.
///
/// The driver performs one non-recursive walk of the body and calls
/// [`enter`](HirVisitor::enter) in pre-order and [`exit`](HirVisitor::exit) in
/// post-order for every node, then [`finish`](HirVisitor::finish) once. A
/// node-at-a-time rule does its work in `enter` (or `exit` for bottom-up facts);
/// a rule that reasons over a set of nodes accumulates in `self` and emits from
/// `finish`.
pub trait HirVisitor {
    /// Visit a node in pre-order (before its children). The default does
    /// nothing.
    fn enter<'db>(
        &mut self,
        node: HirNode<'db>,
        cx: &HirContext<'_, 'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        let _ = (node, cx, out);
    }

    /// Visit a node in post-order (after its children). The default does
    /// nothing.
    fn exit<'db>(
        &mut self,
        node: HirNode<'db>,
        cx: &HirContext<'_, 'db>,
        out: &mut Vec<Diagnostic>,
    ) {
        let _ = (node, cx, out);
    }

    /// Flush any diagnostics that depend on the full set of visited nodes.
    /// Called once after the walk. The default does nothing.
    fn finish(&mut self, cx: &HirContext<'_, '_>, out: &mut Vec<Diagnostic>) {
        let _ = (cx, out);
    }
}

/// Registration handle for one file-level HIR analysis rule.
///
/// A rule that reasons over several bodies of a file at once (the anonymous
/// classes a file declares, the constructors of its classes) or reads both the
/// declarations and the finished [`InferenceResult`] of each body it visits
/// registers here instead of as a per-body [`HirCheck`]. It runs once per
/// file inside [`hir_diagnostics`], gated on its [`codes`](Self::codes) like
/// every check, and receives the [`SemanticContext`] for the declaration
/// model it reads. It may call `vlie_infer::inference`; the semantic tier
/// may not.
pub trait HirFileCheck: Send + Sync {
    /// Stable name for this check (used in test output and logs).
    fn name(&self) -> &'static str;

    /// The diagnostics this check reports, never none. They also decide
    /// whether it runs on a file: the driver skips a check whose every code
    /// is configurable and turned off there, so it costs nothing (REQ-3915),
    /// and a check that also reports a code configuration can't turn off
    /// always runs.
    fn codes(&self) -> &'static [DiagnosticKind];

    /// Run over the file `cx` describes, appending diagnostics to `out`.
    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>);
}

/// Run `checks`, the ones the body's language registry
/// ([`builtin_hir_checks`]) holds and configuration enables, over one
/// function body in a single non-recursive walk, appending diagnostics to
/// `out`.
fn run_checks_on_body(
    cx: &HirContext<'_, '_>,
    checks: &[&dyn HirCheck],
    out: &mut Vec<Diagnostic>,
) {
    let mut visitors: Vec<Box<dyn HirVisitor>> = checks.iter().map(|c| c.visitor()).collect();
    if visitors.is_empty() {
        return;
    }
    let declared = |check: &dyn HirCheck, out: &[Diagnostic], before: usize| {
        vlie_common::debug_assert_declared_codes(
            check.name(),
            check.codes(),
            out.get(before..).unwrap_or_default(),
        );
    };
    walk_body(&cx.bwsm.body, |step| {
        for (check, v) in checks.iter().zip(visitors.iter_mut()) {
            let before = out.len();
            match step {
                WalkStep::Enter(node) => v.enter(node, cx, out),
                WalkStep::Exit(node) => v.exit(node, cx, out),
            }
            declared(*check, out, before);
        }
    });
    for (check, v) in checks.iter().zip(visitors.iter_mut()) {
        let before = out.len();
        v.finish(cx, out);
        declared(*check, out, before);
    }
}

/// The built-in HIR checks that apply to `language`.
pub fn builtin_hir_checks(language: Language) -> &'static [&'static dyn HirCheck] {
    match language {
        Language::Java => &[&divzero::DivisionByZero, &java::SimplifiableLibraryCalls],
        Language::Kotlin | Language::KotlinScript => kotlin::body_checks(),
        _ => &[],
    }
}

/// The built-in file-level HIR checks that apply to `language`.
pub fn builtin_hir_file_checks(language: Language) -> &'static [&'static dyn HirFileCheck] {
    match language {
        Language::Java => java::file_checks(),
        Language::Kotlin | Language::KotlinScript => kotlin::file_checks(),
        _ => &[],
    }
}

/// HIR analysis diagnostics for a whole file.
///
/// Enumerates the file's functions ([`file_functions`]) and field
/// initializers ([`file_field_initializers`]), builds a [`HirContext`] over
/// each finished body and inference result, and runs the built-in
/// [`HirCheck`]s the configuration enables in one non-recursive walk per body.
/// With none enabled it reads no inference result. A Salsa query, so its
/// output is memoized and recomputed only when the bodies and inference
/// results it reads change.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn hir_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    let language = file.language(db);
    let file_id = file.file_id(db);
    let checks: Vec<&dyn HirCheck> = builtin_hir_checks(language)
        .iter()
        .copied()
        .filter(|c| crate::semantic::gate_open(db, file_id, c.codes()))
        .collect();
    let file_checks: Vec<&dyn HirFileCheck> = builtin_hir_file_checks(language)
        .iter()
        .copied()
        .filter(|c| crate::semantic::gate_open(db, file_id, c.codes()))
        .collect();
    let _span =
        vlie_common::phase_spans::enter(vlie_common::counters::AnalysisPhase::SemanticChecks);
    let mut out = Vec::new();
    let functions = file_functions(db, file);
    if !file_checks.is_empty() {
        let cx = SemanticContext::new(db, file);
        // A file check inspects the bodies of the file, its field
        // initializers included: they are the constructs it counts
        // (REQ-3916).
        let bodies = (functions.len() + file_field_initializers(db, file).len()) as u64;
        for check in &file_checks {
            let before = out.len();
            check.check(&cx, &mut out);
            vlie_common::debug_assert_declared_codes(
                check.name(),
                check.codes(),
                out.get(before..).unwrap_or_default(),
            );
            vlie_common::counters::record_stage(check.codes(), bodies);
        }
    }
    for &func in &functions {
        // Lowering reports its own diagnostics, such as an internal depth limit
        // (REQ-9889), into the body's source map.
        out.extend(
            function_body(db, func)
                .source_map
                .diagnostics
                .iter()
                .cloned(),
        );
    }
    if !checks.is_empty() {
        for func in functions
            .into_iter()
            .chain(file_field_initializers(db, file))
        {
            // The counter counts the bodies the checks run on.
            crate::counters::HIR_CHECK_BODIES.incr();
            let bwsm = function_body(db, func);
            let infer = inference(db, func);
            let cx = HirContext {
                db,
                func,
                file,
                language,
                bwsm: &bwsm,
                inference: &infer,
                cfg: OnceCell::new(),
            };
            run_checks_on_body(&cx, &checks, &mut out);
        }
    }
    out.sort_by_key(|d| (d.range.start(), d.range.end()));
    Arc::from(out)
}

/// Set this module's memo capacity. The generated setter is private to the
/// module that declares the query, so each one needs its own door.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    hir_diagnostics::set_lru_capacity(db, cap);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use vlie_common::depth;
    use vlie_salsa::TestDb;

    /// A toy check that counts how many nodes the walk enters, proving the
    /// framework wires a visitor through the non-recursive walk end to end.
    struct CountingCheck;

    thread_local! {
        static ENTERED: Cell<usize> = const { Cell::new(0) };
    }

    struct CountingVisitor;
    impl HirVisitor for CountingVisitor {
        fn enter<'db>(
            &mut self,
            _node: HirNode<'db>,
            _cx: &HirContext<'_, 'db>,
            _out: &mut Vec<Diagnostic>,
        ) {
            ENTERED.with(|c| c.set(c.get() + 1));
        }
    }
    impl HirCheck for CountingCheck {
        fn name(&self) -> &'static str {
            "counting"
        }
        fn codes(&self) -> &'static [DiagnosticKind] {
            &[DiagnosticKind::DivisionByConstantZero]
        }
        fn visitor(&self) -> Box<dyn HirVisitor> {
            Box::new(CountingVisitor)
        }
    }

    #[test]
    fn walk_visits_every_node_of_a_body() {
        let (mut db, sf) = TestDb::single_java("class T { int f() { int x = 1 + 2; return x; } }");
        db.seal_workspace();
        let checks: [&dyn HirCheck; 1] = [&CountingCheck];
        ENTERED.with(|c| c.set(0));
        let mut total = 0usize;
        for func in file_functions(db.db(), sf) {
            let bwsm = function_body(db.db(), func);
            let infer = inference(db.db(), func);
            let cx = HirContext {
                db: db.db(),
                func,
                file: sf,
                language: Language::Java,
                bwsm: &bwsm,
                inference: &infer,
                cfg: OnceCell::new(),
            };
            let mut out = Vec::new();
            run_checks_on_body(&cx, &checks, &mut out);
            total += ENTERED.with(|c| c.get());
            ENTERED.with(|c| c.set(0));
        }
        // Block, Let, `1+2`, `1`, `2`, Return, `x` — the body has several nodes;
        // the exact count is not the point, only that the walk drove the visitor.
        assert!(
            total >= 5,
            "walk should have entered several nodes, got {total}"
        );
    }

    /// The stack the Rust runtime gives a spawned thread by default. The test
    /// sets it outright, so `RUST_MIN_STACK` can't widen it.
    const DEFAULT_THREAD_STACK: usize = 2 * 1024 * 1024;

    #[test]
    fn deep_analysis_of_nested_java_on_the_default_stack() {
        // Each unbraced loop wraps its body in three HIR expressions.
        let nesting = depth::MAX_DEPTH as usize * 3 / 4;
        let prefix = format!(
            "public class C {{ public C(boolean c) {{ int unset; {}",
            "while (c) ".repeat(nesting),
        );
        let source = format!(
            "{prefix}{{ var v; Nope n = null; int d = 1 / 0; unset++; open(); }} }} public void open() {{}} }}"
        );
        check_deep_analysis(
            Language::Java,
            &source,
            prefix.len(),
            [
                (DiagnosticKind::JVarWithoutInitializer, "var v;"),
                (DiagnosticKind::UnresolvedTypeRef, "Nope"),
                (DiagnosticKind::DivisionByConstantZero, "0"),
                (DiagnosticKind::VariableMightNotBeInitialized, "unset"),
            ],
            &[(DiagnosticKind::PossibleThisEscape, "(")],
        );
    }

    #[test]
    fn deep_analysis_of_nested_kotlin_on_the_default_stack() {
        let nesting = depth::MAX_DEPTH as usize * 3 / 4;
        let prefix = format!(
            "fun f(c: Boolean) {{ val unset: Int; {}",
            "while (c) {".repeat(nesting),
        );
        let source = format!(
            "{prefix}this; val d = 1 / 0; unset + 1; break@nope{} }}",
            "}".repeat(nesting),
        );
        check_deep_analysis(
            Language::Kotlin,
            &source,
            prefix.len(),
            [
                (DiagnosticKind::KUndefinedLabel, "@nope"),
                (DiagnosticKind::KNoThis, "this"),
                (DiagnosticKind::KDivisionByZero, "1 / 0"),
                (DiagnosticKind::KUninitializedVariable, "unset"),
            ],
            &[],
        );
    }

    /// Run the syntax, semantic, HIR and flow drivers over `source` on a
    /// default-size stack. Each must report its `expected` kind once, at the
    /// given text past `innermost`, the offset where the deepest block starts.
    /// The syntax kind comes from a check that walks the tree, since a lexer
    /// finding would survive a walk that stops short.
    ///
    /// The parser and HIR lowering recurse up to [`depth::MAX_DEPTH`] levels,
    /// so the bodies are lowered first, on a stack of the analysis workers'
    /// size. Every other query is first computed on the small stack.
    fn check_deep_analysis(
        language: Language,
        source: &str,
        innermost: usize,
        expected: [(DiagnosticKind, &str); 4],
        extra_hir: &[(DiagnosticKind, &str)],
    ) {
        std::thread::scope(|scope| {
            std::thread::Builder::new()
                .stack_size(depth::stack_size())
                .spawn_scoped(scope, move || {
                    let (mut db, file) = match language {
                        Language::Java => TestDb::single_java(source),
                        _ => TestDb::single_kotlin(source),
                    };
                    db.seal_workspace();
                    enable_all(
                        &mut db,
                        &[
                            DiagnosticKind::DivisionByConstantZero,
                            DiagnosticKind::PossibleThisEscape,
                        ],
                    );
                    assert_lowered_past_the_depth_limit(db.db(), file, innermost);
                    std::thread::scope(|scope| {
                        // The database moves by `&mut`: it is `Send`, not `Sync`.
                        let db = &mut db;
                        std::thread::Builder::new()
                            .stack_size(DEFAULT_THREAD_STACK)
                            .spawn_scoped(scope, move || {
                                let db = db.db();
                                let passes = [
                                    vlie_parser::queries::syntax_diagnostics(db, file),
                                    crate::semantic::semantic_diagnostics(db, file),
                                    hir_diagnostics(db, file),
                                    vlie_cfg::file_flow_diagnostics(db, file),
                                ];
                                for (reported, (kind, text)) in passes.iter().zip(expected) {
                                    let found: Vec<_> = reported
                                        .iter()
                                        .filter(|d| d.kind == kind)
                                        .map(|d| {
                                            assert!(usize::from(d.range.start()) >= innermost);
                                            source[d.range].trim()
                                        })
                                        .collect();
                                    assert_eq!(found, [text], "{kind:?} in {reported:?}");
                                }
                                for &(kind, text) in extra_hir {
                                    let found: Vec<_> = passes[2]
                                        .iter()
                                        .filter(|d| d.kind == kind)
                                        .map(|d| {
                                            assert!(usize::from(d.range.start()) >= innermost);
                                            source[d.range].trim()
                                        })
                                        .collect();
                                    assert_eq!(found, [text], "{kind:?} in {:?}", passes[2]);
                                }
                            })
                            .expect("spawn the default-stack thread")
                            .join()
                            .expect("the diagnostic drivers completed");
                    });
                })
                .expect("spawn the lowering thread")
                .join()
                .expect("the deep analysis completed");
        });
    }

    /// Lower every body of `file` and require that the code past `innermost`
    /// sits deeper in the HIR than [`depth::MAX_DEPTH`], with no subtree
    /// dropped for the depth limit.
    fn assert_lowered_past_the_depth_limit(db: &dyn Db, file: SourceFile, innermost: usize) {
        let mut deepest = 0;
        for func in file_functions(db, file) {
            let body = function_body(db, func);
            assert!(body.source_map.diagnostics.is_empty());
            let mut level = 0;
            walk_body(&body.body, |step| match step {
                WalkStep::Enter(node) => {
                    level += u32::from(node.as_expr().is_some());
                    if let Some(expr) = node.as_expr()
                        && usize::from(body.source_map.expr_range(expr).start()) >= innermost
                    {
                        deepest = deepest.max(level);
                    }
                }
                WalkStep::Exit(node) => level -= u32::from(node.as_expr().is_some()),
            });
        }
        assert!(deepest > depth::MAX_DEPTH, "innermost code is at {deepest}");
    }

    /// Turn on `kind`, which is off by default.
    fn enable(db: &mut TestDb, kind: DiagnosticKind) {
        enable_all(db, &[kind]);
    }

    /// Turn on each diagnostic in `kinds`, which are off by default.
    fn enable_all(db: &mut TestDb, kinds: &[DiagnosticKind]) {
        let config = vlie_salsa::DiagnosticsConfig::new(
            db.db(),
            Default::default(),
            Default::default(),
            kinds
                .iter()
                .map(|kind| (kind.code().to_string(), kind.default_severity()))
                .collect(),
            Default::default(),
            true,
            None,
            None,
        );
        db.db_mut().set_diagnostics_config(config);
    }

    /// The HIR diagnostics of `source` with J32002 turned on, so the
    /// division check runs over every body.
    fn with_division_check_on(source: &str) -> Arc<[Diagnostic]> {
        let (mut db, sf) = TestDb::single_java(source);
        db.seal_workspace();
        enable(&mut db, DiagnosticKind::DivisionByConstantZero);
        hir_diagnostics(db.db(), sf)
    }

    #[test]
    fn a_body_with_no_finding_yields_no_diagnostics() {
        let reported = with_division_check_on("class T { int f(int a) { return a / 2; } }");
        assert!(reported.is_empty(), "{reported:?}");
    }

    #[test]
    fn the_enabled_division_check_reports_a_constant_zero_divisor() {
        let reported = with_division_check_on("class T { int f(int a) { return a / 0; } }");
        let kinds: Vec<DiagnosticKind> = reported.iter().map(|d| d.kind).collect();
        assert_eq!(kinds, [DiagnosticKind::DivisionByConstantZero]);
    }

    /// The kinds `hir_diagnostics` reports for `source`.
    fn reported_kinds(source: &str) -> Vec<DiagnosticKind> {
        let (mut db, sf) = TestDb::single_java(source);
        db.seal_workspace();
        hir_diagnostics(db.db(), sf)
            .iter()
            .map(|d| d.kind)
            .collect()
    }

    /// A file check runs inside `hir_diagnostics`: J24002 for a read of an
    /// instance field in a constructor's early construction context, which
    /// resolution decides.
    #[test]
    fn a_file_check_reports_an_early_instance_field_read() {
        let kinds = reported_kinds("class T { int f; T() { this(f); } T(int a) { } }");
        assert_eq!(kinds, [DiagnosticKind::ReferenceBeforeConstructorCalled]);
    }

    #[test]
    fn a_file_check_reports_nothing_for_a_clean_file() {
        let kinds = reported_kinds("class T { int f; T() { this(1); } T(int a) { f = a; } }");
        assert!(kinds.is_empty(), "{kinds:?}");
    }

    /// Every built-in HIR check reports a code, so configuration can turn
    /// it off (REQ-3915).
    #[test]
    fn every_hir_check_reports_a_code() {
        for language in [Language::Java, Language::Kotlin] {
            for check in builtin_hir_file_checks(language) {
                assert!(
                    !check.codes().is_empty(),
                    "{} reports no code",
                    check.name()
                );
            }
            for check in builtin_hir_checks(language) {
                assert!(
                    !check.codes().is_empty(),
                    "{} reports no code",
                    check.name()
                );
            }
        }
    }

    #[test]
    fn context_exposes_body_scopes_and_lazy_cfg() {
        struct InspectCheck;
        thread_local! {
            static SAW_SCOPES_AND_CFG: Cell<bool> = const { Cell::new(false) };
        }
        struct InspectVisitor;
        impl HirVisitor for InspectVisitor {
            fn finish(&mut self, cx: &HirContext<'_, '_>, _out: &mut Vec<Diagnostic>) {
                let scopes = cx.scopes();
                let cfg = cx.cfg();
                let reachable = vlie_cfg::reachable_blocks(cfg);
                let ok = !scopes.expr_scopes.is_empty() && reachable.contains(&cfg.exit);
                SAW_SCOPES_AND_CFG.with(|seen| seen.set(ok));
            }
        }
        impl HirCheck for InspectCheck {
            fn name(&self) -> &'static str {
                "inspect-scopes-cfg"
            }
            fn codes(&self) -> &'static [DiagnosticKind] {
                &[DiagnosticKind::DivisionByConstantZero]
            }
            fn visitor(&self) -> Box<dyn HirVisitor> {
                Box::new(InspectVisitor)
            }
        }

        let (mut db, sf) = TestDb::single_java("class T { int f() { int x = 1; return x; } }");
        db.seal_workspace();
        let func = file_functions(db.db(), sf)[0];
        let bwsm = function_body(db.db(), func);
        let infer = inference(db.db(), func);
        let cx = HirContext {
            db: db.db(),
            func,
            file: sf,
            language: Language::Java,
            bwsm: &bwsm,
            inference: &infer,
            cfg: OnceCell::new(),
        };
        SAW_SCOPES_AND_CFG.with(|seen| seen.set(false));
        let mut out = Vec::new();
        run_checks_on_body(&cx, &[&InspectCheck], &mut out);
        assert!(SAW_SCOPES_AND_CFG.with(Cell::get));
    }

    #[test]
    fn context_check_enabled_follows_file_configuration() {
        let (mut db, sf) = TestDb::single_java("class T { int f() { return 1; } }");
        db.seal_workspace();
        {
            let func = file_functions(db.db(), sf)[0];
            let bwsm = function_body(db.db(), func);
            let infer = inference(db.db(), func);
            let cx = HirContext {
                db: db.db(),
                func,
                file: sf,
                language: Language::Java,
                bwsm: &bwsm,
                inference: &infer,
                cfg: OnceCell::new(),
            };
            assert!(!cx.check_enabled(DiagnosticKind::DivisionByConstantZero));
        }

        enable(&mut db, DiagnosticKind::DivisionByConstantZero);
        let func = file_functions(db.db(), sf)[0];
        let bwsm = function_body(db.db(), func);
        let infer = inference(db.db(), func);
        let cx = HirContext {
            db: db.db(),
            func,
            file: sf,
            language: Language::Java,
            bwsm: &bwsm,
            inference: &infer,
            cfg: OnceCell::new(),
        };
        assert!(cx.check_enabled(DiagnosticKind::DivisionByConstantZero));
    }
}
