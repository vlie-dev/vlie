// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared typed-model check context, visitor traits, multiplexed HIR
//! walker, and diagnostic dispatch.
//!
//! Where syntax analysis runs structural rules on
//! the raw CST and [semantic analysis](vlie_analysis_semantic_context::semantic) needs the declaration
//! model, HIR analysis needs an expression's inferred type, a call's resolution,
//! the enclosing scope, and the CFG block. Type-compatibility, nullability, and
//! call-application diagnostics live here.
//!
//! This is **Layer 2** of the two-layer framework
//! (`project/specs/SPC-0640-analysis-framework.md`): the
//! model builders ([`function_body`], [`inference`]) run first and record facts;
//! this pass reads the finished, immutable model through the [`HirContext`]
//! façade and produces diagnostics. One non-recursive, multiplexed walk
//! ([`vlie_hir_queries::walk_body`]) drives every registered [`HirCheck`]. The
//! `vlie-analysis` crate memoizes each pass in its `hir_diagnostics`
//! Salsa query, so diagnostics are reused and
//! recomputed only when the model parts it reads change. Individual checks are
//! not separate queries — multiplexing keeps the walk single while the query
//! around it is the cache boundary.
//!
//! A check here reads only the finished [`InferenceResult`], never the
//! inference walk's own tables, and runs only on a file where the
//! configuration enables a diagnostic it reports, so a check left off costs
//! no walk (ADR-0862).
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A node is entered before its children and left after them, and the walk then finishes once. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/check_dispatch.rs::a_node_is_entered_before_its_children_and_left_after_them` |
//! | All visitors see each step before the next step starts. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/check_dispatch.rs::every_check_sees_a_node_before_the_next_node_comes` |
//! | Each body of a file is walked once, by a visitor of its own. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/check_dispatch.rs::each_body_of_a_file_is_walked_once_by_its_own_visitor` |
//! | A check runs exactly where the configuration leaves one of its codes on. | configuration, project-model or command-line parsing | REQ-3915 | `tests/crates/vlie-analysis-hir-context-tests/tests/it/check_dispatch.rs::a_check_runs_where_one_of_its_codes_is_on` |
//! | File-level checks run once before any body visitor, even in a file without bodies. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/check_dispatch.rs::a_file_without_a_body_is_still_checked_as_a_whole` |
//! | Fixed file-level codes count the bodies of the file, and configurable checks own their counts. | a pure data structure or algorithm | REQ-3915 | `tests/crates/vlie-analysis-hir-context-tests/tests/it/check_dispatch.rs::a_file_check_counts_the_bodies_for_its_fixed_codes` |
//! | A file whose checks are all off has no body inferred. | incremental recomputation | REQ-3915 | `tests/crates/vlie-analysis-hir-context-tests/tests/it/check_dispatch.rs::checks_that_are_off_infer_no_body` |
//! | A check of implicit receivers infers no body again. | incremental recomputation | REQ-3915 | `tests/crates/vlie-analysis-hir-context-tests/tests/it/check_dispatch.rs::a_check_of_implicit_receivers_infers_no_body_again` |
//! | Reports come back in source order, whichever check and body they are from. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/check_dispatch.rs::reports_come_in_source_order` |
//! | A body walk appends reports to those already collected. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/check_dispatch.rs::a_walk_appends_to_the_reports_it_is_given` |
//! | A debug build stops at a report whose code its check did not declare. | error path no source file can reach | REQ-3915 | `tests/crates/vlie-analysis-hir-context-tests/tests/it/check_dispatch.rs::a_report_the_check_did_not_declare_stops_a_debug_build` |
//! | The flow graph is built on first use, by the provider given, and once. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/hir_context_api.rs::context_respects_explicit_graph_provider_and_caches_once` |
//! | A body without a canonical graph uses its explicit HIR and inference. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/hir_context_api.rs::cached_graph_uses_its_input_on_a_missing_file` |
//! | The context exposes the supplied body, inference, scope tree and source map. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/context_facts.rs::a_context_reads_the_model_it_is_given` |
//! | A range is the one of the file wherever the body stands in it. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/context_facts.rs::a_range_is_the_one_of_the_file_wherever_the_body_stands` |
//! | An unwritten synthetic expression points a diagnostic back to its originating source. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/context_facts.rs::an_expression_the_source_does_not_write_is_reported_where_it_comes_from` |
//! | A captured type reads as its upper bound. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/context_facts.rs::a_captured_type_reads_as_its_upper_bound` |
//! | Missing and explicitly erroneous inferred types stay distinct. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/context_facts.rs::an_absent_type_and_an_error_type_remain_distinct` |
//! | Calls, paths and field accesses read their own resolution tables. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/context_facts.rs::each_kind_of_use_has_a_resolution_of_its_own` |
//! | The implicit receivers of an expression follow the supplied body scopes, with the root scope as fallback. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/hir_context_api.rs::implicit_receivers_follow_the_supplied_body_scopes` |
//! | The bodies of a file share one table of opt-in facts. | a pure data structure or algorithm | — | `tests/crates/vlie-analysis-hir-context-tests/tests/it/context_facts.rs::the_bodies_of_a_file_share_its_opt_in_facts` |

use std::cell::{OnceCell, RefCell};
use std::sync::Arc;

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{
    BindingId, Body, BodyScopes, BodySourceMap, BodyWithSourceMap, DefId, Expr, ExprId,
    FunctionLoc, HirNode, InferenceResult, Stmt, StmtId, WalkStep, file_field_initializers,
    file_functions, function_body, walk_body,
};
use vlie_inference_bodies::{ImplicitReceivers, inference};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::Type;

use vlie_analysis_semantic_context::semantic;
use vlie_analysis_symbols::counters;

use semantic::SemanticContext;

/// The declaration that introduced a local binding during Kotlin opt-in alias
/// tracking.
pub enum OptInLocalSource<'db> {
    /// A function parameter by zero-based index.
    Parameter(usize),
    /// A local `val`/`var` binding statement.
    Let(StmtId<'db>),
}

/// Per-file receiver-alias cache shared across Kotlin opt-in body walks.
#[derive(Default)]
pub struct OptInReceivers<'db> {
    /// Local declarations indexed by owning function and binding.
    pub locals: FxHashMap<FunctionLoc<'db>, FxHashMap<BindingId<'db>, OptInLocalSource<'db>>>,
    /// Memoized alias-origin verdicts per `(function, expr)`.
    pub aliases: FxHashMap<(FunctionLoc<'db>, ExprId<'db>), bool>,
}

/// Per-file experimental-marker resolution cache shared across Kotlin opt-in
/// body walks.
#[derive(Default)]
pub struct OptInFacts<'db> {
    /// Error-level markers declared directly on each class.
    pub classes: FxHashMap<TypeId<'db>, Vec<TypeId<'db>>>,
    /// Receiver-alias tracking state.
    pub receivers: OptInReceivers<'db>,
    /// File-level `@file:OptIn(...)` markers, computed once per file.
    pub file_markers: Option<FxHashSet<TypeId<'db>>>,
    /// Container-level `@OptIn(...)` markers keyed by CST range and kinds.
    pub containers: FxHashMap<(TextRange, SyntaxKind, Option<SyntaxKind>), FxHashSet<TypeId<'db>>>,
}

/// Provider of the control-flow graph for a body check.
pub type GraphProvider<'a, 'db> = fn(&HirContext<'a, 'db>) -> Arc<vlie_cfg_queries::Cfg<'db>>;

/// Facts shared by the body walks of a single file query.
pub struct HirFileContext<'db> {
    file: SourceFile,
    language: Language,
    opt_in: RefCell<OptInFacts<'db>>,
}

impl HirFileContext<'_> {
    /// A shared context for the body walks of `file`.
    pub fn new(db: &dyn Db, file: SourceFile) -> Self {
        Self {
            file,
            language: file.language(db),
            opt_in: RefCell::default(),
        }
    }
}

/// The read-only typed model for one function body, handed to every
/// [`HirVisitor`] during the walk.
///
/// Checks run **inside** the `hir_diagnostics` Salsa query over an already
/// computed, immutable model; every accessor here is a cheap table lookup, or
/// is computed once per body, and none infers the body again. A check may not
/// mutate the model — it can only read facts and push diagnostics.
pub struct HirContext<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    shared: &'a HirFileContext<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    inference: &'a InferenceResult<'db>,
    graph_provider: GraphProvider<'a, 'db>,
    cfg: OnceCell<Arc<vlie_cfg_queries::Cfg<'db>>>,
    receivers: OnceCell<ImplicitReceivers<'db>>,
}

impl<'a, 'db> HirContext<'a, 'db> {
    /// Construct a context over the supplied model and lazy graph provider.
    pub fn new(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        shared: &'a HirFileContext<'db>,
        bwsm: &'a BodyWithSourceMap<'db>,
        inference: &'a InferenceResult<'db>,
        graph_provider: GraphProvider<'a, 'db>,
    ) -> Self {
        Self {
            db,
            func,
            shared,
            bwsm,
            inference,
            graph_provider,
            cfg: OnceCell::new(),
            receivers: OnceCell::new(),
        }
    }

    /// Use the memoized body graph, building from the supplied model on a miss.
    pub fn cached_graph(cx: &Self) -> Arc<vlie_cfg_queries::Cfg<'db>> {
        vlie_cfg_queries::body_flow_graph(cx.db, cx.func).unwrap_or_else(|| Self::input_graph(cx))
    }

    /// Compute the graph from this context’s supplied body and inference.
    pub fn input_graph(cx: &Self) -> Arc<vlie_cfg_queries::Cfg<'db>> {
        Arc::new(vlie_cfg_queries::body_cfg(
            cx.db,
            cx.func,
            cx.file(),
            cx.bwsm,
            cx.inference,
        ))
    }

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
        self.shared.file
    }

    /// The file's language.
    pub fn language(&self) -> Language {
        self.shared.language
    }

    /// Whether the configuration enables `kind` on this file.
    pub fn check_enabled(&self, kind: DiagnosticKind) -> bool {
        vlie_salsa::check_enabled(self.db, self.file().file_id(self.db), kind)
    }

    /// The lowered body being walked.
    pub fn body(&self) -> &'a Body<'db> {
        &self.bwsm.body
    }

    /// The lexical scope tree lowered alongside the body.
    pub fn scopes(&self) -> &'a BodyScopes<'db> {
        &self.bwsm.scopes
    }

    /// The materialized flow graph selected when this context was constructed,
    /// read lazily on first access.
    /// A check that never calls this adds no dependency on flow analysis.
    pub fn cfg(&self) -> &vlie_cfg_queries::Cfg<'db> {
        self.cfg
            .get_or_init(|| (self.graph_provider)(self))
            .as_ref()
    }

    /// The expression at `id`.
    pub fn expr(&self, id: ExprId<'db>) -> &'a Expr<'db> {
        &self.bwsm.body.exprs[id]
    }

    /// The statement at `id`.
    pub fn stmt(&self, id: StmtId<'db>) -> &'a Stmt<'db> {
        &self.bwsm.body.stmts[id]
    }

    /// The type recorded for an expression, or `None` when inference has no
    /// entry. Inference also records error types for erroneous expressions.
    /// A check that needs a confident type must skip both cases. A Java value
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

    /// The implicit receivers in scope at the expression `id` of a Kotlin body,
    /// innermost first.
    pub fn implicit_receivers(&self, id: ExprId<'db>) -> Vec<Type<'db>> {
        let scopes = self.scopes();
        let scope = scopes.expr_scopes.get(&id).copied();
        self.receivers
            .get_or_init(|| ImplicitReceivers::of_body(self.db, self.func))
            .at(
                self.db,
                scopes,
                scope.unwrap_or(scopes.root),
                self.inference,
            )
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
    /// ([`BodySourceMap::expr_diagnostic_range_at`]).
    pub fn expr_diagnostic_range(&self, id: ExprId<'db>) -> rowan::TextRange {
        self.bwsm.source_map.expr_diagnostic_range_at(
            &self.bwsm.body,
            id,
            vlie_hir_queries::body_base_offset(self.db, self.func),
        )
    }

    /// The source range of an expression, if it maps back to the CST.
    pub fn expr_range(&self, id: ExprId<'db>) -> Option<rowan::TextRange> {
        self.bwsm
            .source_map
            .expr_source(id)
            .and_then(|p| p.as_ref())
            .map(|ptr| ptr.file_range(vlie_hir_queries::body_base_offset(self.db, self.func)))
    }

    /// The source range of a statement, if it maps back to the CST.
    pub fn stmt_range(&self, id: StmtId<'db>) -> Option<rowan::TextRange> {
        self.bwsm
            .source_map
            .stmt_source(id)
            .and_then(|p| p.as_ref())
            .map(|ptr| ptr.file_range(vlie_hir_queries::body_base_offset(self.db, self.func)))
    }

    /// The per-file Kotlin opt-in marker cache shared across body walks.
    pub fn opt_in_facts(&self) -> &RefCell<OptInFacts<'db>> {
        &self.shared.opt_in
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
/// file inside `hir_diagnostics`, gated on its [`codes`](Self::codes) like
/// every check, and receives the [`SemanticContext`] for the declaration
/// model it reads. It may call `vlie_inference_bodies::inference`; the semantic tier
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
/// (`builtin_hir_checks`) holds and configuration enables, over one
/// function body in a single non-recursive walk, appending diagnostics to
/// `out`.
pub fn run_checks_on_body(
    cx: &HirContext<'_, '_>,
    checks: &[&dyn HirCheck],
    out: &mut Vec<Diagnostic>,
) {
    if checks.is_empty() {
        return;
    }
    let mut visitors: Vec<Box<dyn HirVisitor>> = checks.iter().map(|c| c.visitor()).collect();
    let declared = |check: &dyn HirCheck, out: &[Diagnostic], before: usize| {
        vlie_diagnostics::debug_assert_declared_codes(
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

/// Run the given per-body and file-level HIR checks over `file`, returning
/// sorted diagnostics.
pub fn run_hir_checks(
    db: &dyn Db,
    file: SourceFile,
    all_body_checks: &[&dyn HirCheck],
    all_file_checks: &[&dyn HirFileCheck],
) -> Arc<[Diagnostic]> {
    let file_id = file.file_id(db);
    let checks: Vec<&dyn HirCheck> = all_body_checks
        .iter()
        .copied()
        .filter(|c| semantic::gate_open(db, file_id, c.codes()))
        .collect();
    let file_checks: Vec<&dyn HirFileCheck> = all_file_checks
        .iter()
        .copied()
        .filter(|c| semantic::gate_open(db, file_id, c.codes()))
        .collect();
    let _span =
        vlie_runtime::phase_spans::enter(vlie_runtime::counters::AnalysisPhase::SemanticChecks);
    let mut out = Vec::new();
    let functions = file_functions(db, file);
    let fields = if checks.is_empty() && file_checks.is_empty() {
        Vec::new()
    } else {
        file_field_initializers(db, file)
    };
    if !file_checks.is_empty() {
        let cx = SemanticContext::new(db, file);
        let bodies = (functions.len() + fields.len()) as u64;
        for check in &file_checks {
            let before = out.len();
            check.check(&cx, &mut out);
            vlie_diagnostics::debug_assert_declared_codes(
                check.name(),
                check.codes(),
                out.get(before..).unwrap_or_default(),
            );
            vlie_runtime::counters::record_stage(check.codes(), bodies);
        }
    }
    for &func in &functions {
        out.extend(
            function_body(db, func)
                .source_map
                .diagnostics_at(vlie_hir_queries::body_base_offset(db, func)),
        );
    }
    if !checks.is_empty() {
        let shared = HirFileContext::new(db, file);
        for func in functions.into_iter().chain(fields) {
            counters::HIR_CHECK_BODIES.incr();
            let bwsm = function_body(db, func);
            let infer = inference(db, func);
            let cx = HirContext::new(db, func, &shared, &bwsm, &infer, HirContext::cached_graph);
            run_checks_on_body(&cx, &checks, &mut out);
        }
    }
    out.sort_by_key(|d| (d.range.start(), d.range.end()));
    Arc::from(out)
}
