// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Dedicated integration-test binary for `vlie_analysis_symbols::counters`.
//!
//! Process-wide atomic counters live in static globals, so this test runs in
//! its own binary and executes its assertions sequentially to avoid racing
//! with unrelated tests on exact counter deltas.

use vlie_test_support as _;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_analysis_symbols::counters::{
    DIAGNOSTICS_COLLECTED, FILES_COLLECTED, HIR_CHECK_BODIES, SEMANTIC_FILES, SEMANTIC_VISITS,
    TYPE_PARAM_OWNERS, snapshot, work_counts,
};
use vlie_analysis_symbols::scope_helpers::type_param_owners;
use vlie_hir_queries::{file_functions, function_body};
use vlie_item_tree::queries::item_tree;
use vlie_parse_queries::queries::full_cst;
use vlie_runtime::counters::{AnalysisPhase, WorkCount, delta};
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

const EXPECTED_SYMBOL_COUNTERS: &[(&str, AnalysisPhase)] = &[
    ("semantic_files", AnalysisPhase::SemanticChecks),
    ("semantic_visits", AnalysisPhase::SemanticChecks),
    ("hir_check_bodies", AnalysisPhase::SemanticChecks),
    ("type_param_owners", AnalysisPhase::SemanticChecks),
    ("files_collected", AnalysisPhase::Collection),
    ("diagnostics_collected", AnalysisPhase::Collection),
];

const EXPECTED_FLOW_COUNTERS: &[&str] = &[
    "flow_bodies",
    "cfgs_built",
    "basic_blocks",
    "flow_block_visits",
    "flow_state_words",
];

fn find_count<'a>(counts: &'a [WorkCount], name: &str) -> &'a WorkCount {
    counts
        .iter()
        .find(|entry| entry.name == name)
        .unwrap_or_else(|| panic!("counter `{name}` missing from snapshot"))
}

fn index_of(counts: &[WorkCount], name: &str) -> usize {
    counts
        .iter()
        .position(|entry| entry.name == name)
        .unwrap_or_else(|| panic!("counter `{name}` missing from work_counts"))
}

fn verify_snapshot_schema_and_phases() {
    let snap = snapshot();
    assert_eq!(
        snap.len(),
        EXPECTED_SYMBOL_COUNTERS.len(),
        "snapshot must expose exactly the six symbol counters"
    );

    let actual: Vec<(&str, AnalysisPhase)> =
        snap.iter().map(|entry| (entry.name, entry.phase)).collect();
    assert_eq!(
        actual, EXPECTED_SYMBOL_COUNTERS,
        "snapshot must preserve exact counter names, phases, and declaration order"
    );

    assert_eq!(
        find_count(&snap, "semantic_files").value,
        SEMANTIC_FILES.get()
    );
    assert_eq!(
        find_count(&snap, "semantic_visits").value,
        SEMANTIC_VISITS.get()
    );
    assert_eq!(
        find_count(&snap, "hir_check_bodies").value,
        HIR_CHECK_BODIES.get()
    );
    assert_eq!(
        find_count(&snap, "type_param_owners").value,
        TYPE_PARAM_OWNERS.get()
    );
    assert_eq!(
        find_count(&snap, "files_collected").value,
        FILES_COLLECTED.get()
    );
    assert_eq!(
        find_count(&snap, "diagnostics_collected").value,
        DIAGNOSTICS_COLLECTED.get()
    );
}

fn verify_monotonic_incr_and_add_deltas() {
    let before = snapshot();
    let before_map: FxHashMap<&str, u64> = before.iter().map(|c| (c.name, c.value)).collect();

    // `add(0)` must leave every counter unchanged.
    SEMANTIC_FILES.add(0);
    SEMANTIC_VISITS.add(0);
    HIR_CHECK_BODIES.add(0);
    TYPE_PARAM_OWNERS.add(0);
    FILES_COLLECTED.add(0);
    DIAGNOSTICS_COLLECTED.add(0);
    assert_eq!(
        snapshot(),
        before,
        "adding zero must not change any counter"
    );

    // Increment and add distinct amounts to each of the six counters.
    SEMANTIC_FILES.incr();
    SEMANTIC_FILES.add(2);

    SEMANTIC_VISITS.add(17);

    HIR_CHECK_BODIES.incr();
    HIR_CHECK_BODIES.incr();

    TYPE_PARAM_OWNERS.add(5);
    TYPE_PARAM_OWNERS.incr();

    FILES_COLLECTED.add(4);

    DIAGNOSTICS_COLLECTED.incr();
    DIAGNOSTICS_COLLECTED.add(11);

    let expected_deltas: &[(&str, u64)] = &[
        ("semantic_files", 3),
        ("semantic_visits", 17),
        ("hir_check_bodies", 2),
        ("type_param_owners", 6),
        ("files_collected", 4),
        ("diagnostics_collected", 12),
    ];

    assert_eq!(SEMANTIC_FILES.get(), before_map["semantic_files"] + 3);
    assert_eq!(SEMANTIC_VISITS.get(), before_map["semantic_visits"] + 17);
    assert_eq!(HIR_CHECK_BODIES.get(), before_map["hir_check_bodies"] + 2);
    assert_eq!(TYPE_PARAM_OWNERS.get(), before_map["type_param_owners"] + 6);
    assert_eq!(FILES_COLLECTED.get(), before_map["files_collected"] + 4);
    assert_eq!(
        DIAGNOSTICS_COLLECTED.get(),
        before_map["diagnostics_collected"] + 12
    );

    let after = snapshot();
    let diff = delta(&before, &after);
    assert_eq!(diff.len(), expected_deltas.len());
    for &(name, expected) in expected_deltas {
        assert_eq!(
            find_count(&after, name).value,
            before_map[name] + expected,
            "snapshot value mismatch for `{name}`"
        );
        assert_eq!(
            find_count(&diff, name).value,
            expected,
            "delta value mismatch for `{name}`"
        );
    }
}

fn verify_type_param_owners_real_traversal() {
    let source = r#"
class Outer<A> {
    class Middle<B> {
        <C> void method(C value) {
            int local = 1;
        }
    }
}
"#;
    let (mut db, sf) = TestDb::single_java(source);
    db.seal_workspace();
    let root = full_cst(db.db(), sf).cst();
    let var_decl = root
        .descendants()
        .find(|n| n.kind() == SyntaxKind::LOCAL_VAR_DECL)
        .expect("local variable declaration present");

    let before = TYPE_PARAM_OWNERS.get();
    let visited = type_param_owners(&var_decl).count();
    let after = TYPE_PARAM_OWNERS.get();

    // Enclosing owners: method `<C>`, `Middle<B>`, `Outer<A>`.
    assert_eq!(visited, 3);
    assert_eq!(
        after - before,
        visited as u64,
        "type_param_owners walk must increment TYPE_PARAM_OWNERS once per owning declaration"
    );
}

fn verify_work_counts_ordering_and_layer_coverage() {
    let all = work_counts();
    assert!(!all.is_empty());

    // 1. Phase indices must be monotonically non-decreasing.
    for pair in all.windows(2) {
        assert!(
            pair[0].phase.index() <= pair[1].phase.index(),
            "work_counts out of phase order: {} ({:?}) before {} ({:?})",
            pair[0].name,
            pair[0].phase,
            pair[1].name,
            pair[1].phase
        );
    }

    // 2. Every counter name across the workspace must be unique.
    let mut seen_names: FxHashSet<&'static str> = FxHashSet::default();
    for entry in &all {
        assert!(
            seen_names.insert(entry.name),
            "duplicate counter name `{}` in work_counts()",
            entry.name
        );
    }

    // 3. Every one of the eight pipeline phases must be represented.
    let represented_phases: FxHashSet<AnalysisPhase> = all.iter().map(|c| c.phase).collect();
    for phase in AnalysisPhase::ALL {
        assert!(
            represented_phases.contains(&phase),
            "phase {phase:?} missing from work_counts()"
        );
    }

    // 4. Every upstream layer's counters must appear with matching phase.
    let layer_snapshots: &[(&str, Vec<WorkCount>)] = &[
        (
            "vlie-parse-queries",
            vlie_parse_queries::counters::snapshot(),
        ),
        ("vlie-item-tree", vlie_item_tree::counters::snapshot()),
        ("vlie-hir-queries", vlie_hir_queries::counters::snapshot()),
        (
            "vlie-name-resolution",
            vlie_name_resolution::counters::snapshot(),
        ),
        (
            "vlie-inference-bodies",
            vlie_inference_bodies::counters::snapshot(),
        ),
        ("vlie-analysis-symbols", snapshot()),
    ];

    let mut expected_total = EXPECTED_FLOW_COUNTERS.len();
    for (crate_name, layer) in layer_snapshots {
        assert!(
            !layer.is_empty(),
            "{crate_name} snapshot should not be empty"
        );
        expected_total += layer.len();
        for counter in layer {
            let entry = find_count(&all, counter.name);
            assert_eq!(
                entry.phase, counter.phase,
                "phase mismatch for `{}` from {crate_name}",
                counter.name
            );
        }
    }

    // Also verify the Flow layer counters (`vlie-cfg-model`) are present in Flow phase.
    for &flow_name in EXPECTED_FLOW_COUNTERS {
        let entry = find_count(&all, flow_name);
        assert_eq!(
            entry.phase,
            AnalysisPhase::Flow,
            "flow counter `{flow_name}` must belong to AnalysisPhase::Flow"
        );
    }

    assert_eq!(
        all.len(),
        expected_total,
        "work_counts() should contain exactly the union of all seven layer snapshots"
    );

    // 5. Within shared phases, stable sort must preserve pipeline crate order.
    assert!(
        index_of(&all, "item_trees") < index_of(&all, "bodies_lowered"),
        "vlie-item-tree counters must precede vlie-hir-queries ItemTree counters"
    );
    assert!(
        index_of(&all, "scope_probes") < index_of(&all, "import_maps"),
        "vlie-hir-queries Resolution counters must precede vlie-name-resolution counters"
    );
    assert!(
        index_of(&all, "syntax_check_visits") < index_of(&all, "semantic_files"),
        "vlie-parse-queries SemanticChecks counters must precede vlie-analysis-symbols counters"
    );

    // Relative order of our six counters inside work_counts() must match snapshot().
    let semantic_indices = [
        index_of(&all, "semantic_files"),
        index_of(&all, "semantic_visits"),
        index_of(&all, "hir_check_bodies"),
        index_of(&all, "type_param_owners"),
    ];
    for pair in semantic_indices.windows(2) {
        assert!(
            pair[0] < pair[1],
            "SemanticChecks symbol counters out of order"
        );
    }
    assert!(
        index_of(&all, "files_collected") < index_of(&all, "diagnostics_collected"),
        "Collection symbol counters out of order"
    );
}

fn verify_work_counts_reflects_increments_and_pipeline_work() {
    let before = work_counts();

    SEMANTIC_FILES.incr();
    SEMANTIC_VISITS.add(9);
    HIR_CHECK_BODIES.add(3);
    TYPE_PARAM_OWNERS.incr();
    FILES_COLLECTED.add(2);
    DIAGNOSTICS_COLLECTED.add(7);

    let after_manual = work_counts();
    let manual_diff = delta(&before, &after_manual);

    let expected_manual: FxHashMap<&str, u64> = FxHashMap::from_iter([
        ("semantic_files", 1),
        ("semantic_visits", 9),
        ("hir_check_bodies", 3),
        ("type_param_owners", 1),
        ("files_collected", 2),
        ("diagnostics_collected", 7),
    ]);

    for entry in &manual_diff {
        let expected = expected_manual.get(entry.name).copied().unwrap_or(0);
        assert_eq!(
            entry.value, expected,
            "unexpected work_counts() delta for `{}`",
            entry.name
        );
    }

    // Exercise real upstream pipeline queries and confirm work_counts() captures them.
    let before_pipeline = work_counts();
    let (mut db, sf) = TestDb::single_java(
        "package p; import java.util.List; class Work { int f() { return 42; } }",
    );
    db.seal_workspace();
    let _cst = full_cst(db.db(), sf);
    let _tree = item_tree(db.db(), sf);
    let funcs = file_functions(db.db(), sf);
    assert!(!funcs.is_empty());
    let _body = function_body(db.db(), funcs[0]);

    let after_pipeline = work_counts();
    let pipeline_diff = delta(&before_pipeline, &after_pipeline);
    assert!(
        find_count(&pipeline_diff, "files_lexed").value >= 1,
        "lexing a fresh file must advance files_lexed in work_counts()"
    );
    assert!(
        find_count(&pipeline_diff, "full_parses").value >= 1,
        "full_cst must advance full_parses in work_counts()"
    );
    assert!(
        find_count(&pipeline_diff, "item_trees").value >= 1,
        "item_tree must advance item_trees in work_counts()"
    );
    assert!(
        find_count(&pipeline_diff, "bodies_lowered").value >= 1,
        "function_body must advance bodies_lowered in work_counts()"
    );
    assert_eq!(
        find_count(&pipeline_diff, "semantic_files").value,
        0,
        "unrelated upstream queries must not alter semantic_files"
    );
}

#[test]
fn symbol_counters_and_work_counts_report_every_layer() {
    verify_snapshot_schema_and_phases();
    verify_monotonic_incr_and_add_deltas();
    verify_type_param_owners_real_traversal();
    verify_work_counts_ordering_and_layer_coverage();
    verify_work_counts_reflects_increments_and_pipeline_work();
}
