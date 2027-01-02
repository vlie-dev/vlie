// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Contract tests for `vlie-cfg-queries` flow queries, memo reuse (`#201`),
//! memo budgets, `FlowBody`, `body_flow_graph`, `body_cfg`, and `kotlin_body_cfg`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rustc_hash::FxHashMap;
use vlie_cfg_model::builder::KotlinInputs;
use vlie_cfg_queries::flow_body::kotlin_body_cfg;
use vlie_cfg_queries::{
    CfgOp, FlowBody, body_cfg, body_flow_graph, file_flow_diagnostics, flow_diagnostics,
    not_effectively_final_locals, set_memo_capacity,
};
use vlie_core::{Language, MemoBudget};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_hir_queries::flow::flow_skeleton;
use vlie_hir_queries::{
    BodyOwner, DefKind, FunctionLoc, ItemLoc, file_functions, function_body, is_initializer,
};
use vlie_inference_bodies::inference;
use vlie_salsa::{DiagnosticsConfig, SourceFile, TestDb};

fn find_func<'db>(
    db: &'db TestDb,
    sf: SourceFile,
    lang: Language,
    suffix: &str,
) -> FunctionLoc<'db> {
    let funcs = match lang {
        Language::Java => collect_java_functions(db, sf),
        _ => collect_kotlin_functions(db, sf),
    };
    funcs
        .iter()
        .find(|(label, _)| label.ends_with(suffix))
        .map(|(_, loc)| *loc)
        .unwrap_or_else(|| {
            let labels: Vec<_> = funcs.iter().map(|(l, _)| l.as_str()).collect();
            panic!("{lang:?} function `{suffix}` not found in {labels:?}");
        })
}

fn find_java_func<'db>(db: &'db TestDb, sf: SourceFile, suffix: &str) -> FunctionLoc<'db> {
    find_func(db, sf, Language::Java, suffix)
}

fn find_kotlin_func<'db>(db: &'db TestDb, sf: SourceFile, suffix: &str) -> FunctionLoc<'db> {
    find_func(db, sf, Language::Kotlin, suffix)
}

fn normalized_diags(diags: &[Diagnostic]) -> Vec<Diagnostic> {
    let mut out = diags.to_vec();
    out.sort_by(|a, b| {
        (a.range.start(), a.range.end(), a.kind.code(), &a.args).cmp(&(
            b.range.start(),
            b.range.end(),
            b.kind.code(),
            &b.args,
        ))
    });
    out
}

fn diag_kinds(diags: &[Diagnostic]) -> Vec<DiagnosticKind> {
    let mut kinds: Vec<_> = diags.iter().map(|d| d.kind).collect();
    kinds.sort_by_key(|k| k.code());
    kinds
}

fn enable_specific_diagnostics(db: &mut TestDb, kinds: &[DiagnosticKind]) {
    let overrides: BTreeMap<String, Severity> = kinds
        .iter()
        .map(|kind| (kind.code().to_owned(), kind.default_severity()))
        .collect();
    let config = DiagnosticsConfig::new(
        db.db(),
        BTreeSet::new(),
        BTreeSet::new(),
        overrides,
        BTreeMap::new(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
}

fn db_with_flow_counters() -> (TestDb, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let flow_execs = Arc::new(AtomicUsize::new(0));
    let cfg_execs = Arc::new(AtomicUsize::new(0));
    let flow_hook = Arc::clone(&flow_execs);
    let cfg_hook = Arc::clone(&cfg_execs);
    let db = TestDb::with_event_hook(move |event| {
        if let salsa::EventKind::WillExecute { .. } = event.kind {
            let rendered = format!("{event:?}");
            if rendered.contains("flow_diagnostics") && !rendered.contains("file_flow_diagnostics")
            {
                flow_hook.fetch_add(1, Ordering::Relaxed);
            }
            if rendered.contains("body_flow_graph") {
                cfg_hook.fetch_add(1, Ordering::Relaxed);
            }
        }
    });
    (db, flow_execs, cfg_execs)
}

fn assert_three_func_memo_reuse(
    lang: Language,
    versions: [&str; 3],
    names: [&str; 3],
    expected: [DiagnosticKind; 3],
) {
    let [v1, v2, v3] = versions;
    assert_eq!(
        v1.len(),
        v2.len(),
        "v1 and v2 must have identical byte length"
    );
    let fresh_diags = |src: &str| {
        let mut fresh = TestDb::new();
        let (fsf, _) = fresh.add_file_lang(src, lang);
        fresh.seal_workspace();
        normalized_diags(&file_flow_diagnostics(fresh.db(), fsf))
    };

    let (mut db, flow_execs, cfg_execs) = db_with_flow_counters();
    let (sf, _) = db.add_file_lang(v1, lang);
    db.seal_workspace();

    let (f1_before, f2_before, f3_before) = {
        let _ = file_flow_diagnostics(db.db(), sf);
        (
            flow_diagnostics(db.db(), find_func(&db, sf, lang, names[0])),
            flow_diagnostics(db.db(), find_func(&db, sf, lang, names[1])),
            flow_diagnostics(db.db(), find_func(&db, sf, lang, names[2])),
        )
    };
    assert_eq!(diag_kinds(&f1_before), vec![expected[0]]);
    assert!(f2_before.is_empty());
    assert_eq!(diag_kinds(&f3_before), vec![expected[2]]);

    // Same-byte-length edit to `f2`: `f1` and `f3` keep exact memoized Arcs.
    flow_execs.store(0, Ordering::Relaxed);
    cfg_execs.store(0, Ordering::Relaxed);
    db.set_file_text(sf, v2);
    let file_v2 = file_flow_diagnostics(db.db(), sf);
    assert_eq!(flow_execs.load(Ordering::Relaxed), 1);
    assert_eq!(cfg_execs.load(Ordering::Relaxed), 1);
    {
        let f1_after = flow_diagnostics(db.db(), find_func(&db, sf, lang, names[0]));
        let f2_after = flow_diagnostics(db.db(), find_func(&db, sf, lang, names[1]));
        let f3_after = flow_diagnostics(db.db(), find_func(&db, sf, lang, names[2]));
        assert!(Arc::ptr_eq(&f1_before, &f1_after));
        assert!(Arc::ptr_eq(&f3_before, &f3_after));
        assert!(!Arc::ptr_eq(&f2_before, &f2_after));
        assert_eq!(diag_kinds(&f2_after), vec![expected[1]]);
    }
    assert_eq!(normalized_diags(&file_v2), fresh_diags(v2));

    // Length-changing edit to `f2`: `f1` keeps its memoized Arc, `f3` reuses
    // `body_flow_graph` (only `f2` rebuilds), and shifted ranges match fresh db.
    cfg_execs.store(0, Ordering::Relaxed);
    db.set_file_text(sf, v3);
    let file_v3 = file_flow_diagnostics(db.db(), sf);
    assert_eq!(cfg_execs.load(Ordering::Relaxed), 1);
    assert!(Arc::ptr_eq(
        &f1_before,
        &flow_diagnostics(db.db(), find_func(&db, sf, lang, names[0])),
    ));
    assert_eq!(normalized_diags(&file_v3), fresh_diags(v3));
}

#[test]
fn file_flow_diagnostics_reuses_memoized_flow_diagnostics_for_unchanged_functions() {
    assert_three_func_memo_reuse(
        Language::Java,
        [
            concat!(
                "class C {\n    C() {}\n",
                "    int f1(boolean c) { int a; if (c) a = 1; return a; }\n",
                "    int f2() { int v = 1; return v; }\n",
                "    int f3(boolean c) { if (c) return 1; }\n}\n",
            ),
            concat!(
                "class C {\n    C() {}\n",
                "    int f1(boolean c) { int a; if (c) a = 1; return a; }\n",
                "    int f2() { int v    ; return v; }\n",
                "    int f3(boolean c) { if (c) return 1; }\n}\n",
            ),
            concat!(
                "class C {\n    C() {}\n",
                "    int f1(boolean c) { int a; if (c) a = 1; return a; }\n",
                "    int f2() { int first = 1; int second = first + 2; return second; }\n",
                "    int f3(boolean c) { if (c) return 1; }\n}\n",
            ),
        ],
        [".f1", ".f2", ".f3"],
        [
            DiagnosticKind::VariableMightNotBeInitialized,
            DiagnosticKind::VariableMightNotBeInitialized,
            DiagnosticKind::MissingReturnStatement,
        ],
    );
    assert_three_func_memo_reuse(
        Language::Kotlin,
        [
            concat!(
                "fun f1(c: Boolean): Int { val a: Int; if (c) { a = 1 }; return a }\n",
                "fun f2(): Int { val v: Int = 1; return v }\n",
                "fun f3(c: Boolean): Int { if (c) { return 1 } }\n",
            ),
            concat!(
                "fun f1(c: Boolean): Int { val a: Int; if (c) { a = 1 }; return a }\n",
                "fun f2(): Int { val v: Int    ; return v }\n",
                "fun f3(c: Boolean): Int { if (c) { return 1 } }\n",
            ),
            concat!(
                "fun f1(c: Boolean): Int { val a: Int; if (c) { a = 1 }; return a }\n",
                "fun f2(): Int { val first = 1; val second = first + 2; return second }\n",
                "fun f3(c: Boolean): Int { if (c) { return 1 } }\n",
            ),
        ],
        ["f1", "f2", "f3"],
        [
            DiagnosticKind::KUninitializedVariable,
            DiagnosticKind::KUninitializedVariable,
            DiagnosticKind::KNoReturnInFunctionWithBlockBody,
        ],
    );
}

#[test]
fn set_memo_capacity_preserves_query_results_across_all_budget_variants() {
    let java_src = r#"
class C {
    int m1(boolean c) { int x; if (c) x = 1; return x; }
    int m2() { return 1; int dead = 2; }
    int m3(boolean c) { if (c) return 1; }
    void m4() { final int a = 1; a = 2; }
    int m5() { int x = 1; x = 2; return x; }
}
"#;
    let kt_src = r#"
fun k1(c: Boolean): Int { val x: Int; if (c) { x = 1 }; return x }
fun k2(): Int { return 1; val dead = 2 }
fun k3(c: Boolean): Int { if (c) { return 1 } }
fun k4() { val a = 1; a = 2 }
fun k5(): Int { var x = 1; x = 2; return x }
"#;

    let mut db = TestDb::new();
    let (java_sf, _) = db.add_java(java_src);
    let (kt_sf, _) = db.add_kotlin(kt_src);
    db.seal_workspace();

    let baseline_java = normalized_diags(&file_flow_diagnostics(db.db(), java_sf));
    let baseline_kt = normalized_diags(&file_flow_diagnostics(db.db(), kt_sf));
    assert!(!baseline_java.is_empty());
    assert!(!baseline_kt.is_empty());

    let budgets = [
        MemoBudget::Flush,
        MemoBudget::Pool {
            threads: 0,
            scale: 0,
        },
        MemoBudget::Pool {
            threads: 1,
            scale: 1,
        },
        MemoBudget::Pool {
            threads: 32,
            scale: 1,
        },
        MemoBudget::Pool {
            threads: 16,
            scale: 3,
        },
        MemoBudget::Flush,
        MemoBudget::Restore {
            threads: 1,
            scale: 1,
        },
        MemoBudget::Restore {
            threads: 32,
            scale: 2,
        },
    ];
    for budget in budgets {
        set_memo_capacity(db.db_mut(), budget);
        assert_eq!(
            normalized_diags(&file_flow_diagnostics(db.db(), java_sf)),
            baseline_java
        );
        assert_eq!(
            normalized_diags(&file_flow_diagnostics(db.db(), kt_sf)),
            baseline_kt
        );
        for name in [".m1", ".m2", ".m3", ".m4", ".m5"] {
            let func = find_java_func(&db, java_sf, name);
            assert!(body_flow_graph(db.db(), func).unwrap().blocks.len() >= 2);
            let _ = flow_diagnostics(db.db(), func);
            let _ = not_effectively_final_locals(db.db(), func);
        }
        for name in ["k1", "k2", "k3", "k4", "k5"] {
            let func = find_kotlin_func(&db, kt_sf, name);
            assert!(body_flow_graph(db.db(), func).unwrap().blocks.len() >= 2);
            let _ = flow_diagnostics(db.db(), func);
        }
    }

    // After Restore, all 5 functions stay resident simultaneously.
    let funcs: Vec<_> = [".m1", ".m2", ".m3", ".m4", ".m5"]
        .into_iter()
        .map(|name| find_java_func(&db, java_sf, name))
        .collect();
    let pass1: Vec<_> = funcs
        .iter()
        .map(|&f| flow_diagnostics(db.db(), f))
        .collect();
    let pass2: Vec<_> = funcs
        .iter()
        .map(|&f| flow_diagnostics(db.db(), f))
        .collect();
    for (before, after) in pass1.iter().zip(pass2.iter()) {
        assert!(Arc::ptr_eq(before, after));
    }
}

#[test]
fn flow_body_prepare_and_passes_cover_java_kotlin_and_bodyless_declarations() {
    let java_src = r#"
interface I {
    void ifaceAbstract();
    default int ifaceDefault() { return 1; }
}
abstract class C {
    static { int s = 1; }
    { int i = 2; }
    abstract void absMethod();
    native void nativeMethod();
    interface R { int get(); }

    int passes(boolean cond, Object o) {
        int unread = 10;
        int dead = 1; dead = 2;
        int uninit;
        R r = () -> uninit;
        int mutated = 1; mutated = 2;
        int guardMut = 3; guardMut = 4;
        int effFinal = 5;
        R lambdaCap = () -> mutated + effFinal;
        int sw = switch (o) {
            case String s when guardMut > 0 -> 1;
            default -> 0;
        };
        if (cond) return dead + sw;
        return 0;
        int afterReturn = 99;
    }
}
"#;
    let (mut db, sf) = TestDb::single_java(java_src);
    let (_, other_id) = db.add_file_lang("unknown", Language::Unknown);
    db.seal_workspace();

    let unknown_loc = FunctionLoc::of_member(db.db(), other_id, ItemLoc::top_level(0), 0);
    assert!(FlowBody::prepare(db.db(), unknown_loc).is_none());
    for bodyless in [".ifaceAbstract", ".absMethod", ".nativeMethod"] {
        assert!(FlowBody::prepare(db.db(), find_java_func(&db, sf, bodyless)).is_none());
    }
    assert!(FlowBody::prepare(db.db(), find_java_func(&db, sf, ".ifaceDefault")).is_some());

    let inits: Vec<_> = file_functions(db.db(), sf)
        .into_iter()
        .filter(|&f| is_initializer(db.db(), f))
        .collect();
    assert_eq!(inits.len(), 2);
    for init in inits {
        let fb = FlowBody::prepare(db.db(), init).expect("initializer prepares FlowBody");
        assert!(fb.graph().blocks.len() >= 2);
    }

    let fb = FlowBody::prepare(db.db(), find_java_func(&db, sf, ".passes")).unwrap();
    let graph = fb.graph();
    assert!(!graph.nested.is_empty());
    assert!(!fb.definite_assignment(&graph).errors.is_empty());

    let captures = fb.java_capture_diagnostics(&graph);
    assert_eq!(
        captures.len(),
        2,
        "expected lambda + guard capture: {captures:?}"
    );
    let mut captured_names: Vec<_> = captures
        .iter()
        .map(|d| {
            assert_eq!(d.kind, DiagnosticKind::NonEffectivelyFinalCapture);
            java_src[usize::from(d.range.start())..usize::from(d.range.end())]
                .trim()
                .to_owned()
        })
        .collect();
    captured_names.sort();
    assert_eq!(captured_names, vec!["guardMut", "mutated"]);

    let live = fb.liveness(&graph);
    assert!(!live.unread_locals.is_empty() && !live.dead_stores.is_empty());
    let reach = fb.reachability(&graph);
    assert!(!reach.blocks.is_empty() && !reach.exprs.is_empty());

    let kt_src = r#"
interface KI { fun abstractMethod(); fun defaultMethod(): Int = 1 }
fun ktPasses(cond: Boolean): Int {
    val unread = 10
    var dead = 1; dead = 2
    var captured = 0
    val fn = { captured = 1; captured }
    val uninit: Int; if (cond) { uninit = 1 }
    return uninit + dead
    val afterReturn = 42
}
"#;
    let (mut kt_db, kt_sf) = TestDb::single_kotlin(kt_src);
    let (kts_sf, _) = kt_db.add_file_at("run.kts", "val x = 1\n", Language::KotlinScript);
    kt_db.seal_workspace();

    assert!(
        FlowBody::prepare(
            kt_db.db(),
            find_kotlin_func(&kt_db, kt_sf, ".abstractMethod")
        )
        .is_none()
    );
    assert!(
        FlowBody::prepare(
            kt_db.db(),
            find_kotlin_func(&kt_db, kt_sf, ".defaultMethod")
        )
        .is_some()
    );
    assert!(FlowBody::prepare(kt_db.db(), file_functions(kt_db.db(), kts_sf)[0]).is_some());

    let kt_fb = FlowBody::prepare(kt_db.db(), find_kotlin_func(&kt_db, kt_sf, "ktPasses")).unwrap();
    let kt_graph = kt_fb.graph();
    assert!(kt_fb.java_capture_diagnostics(&kt_graph).is_empty());
    assert!(!kt_fb.definite_assignment(&kt_graph).errors.is_empty());
    let kt_live = kt_fb.liveness(&kt_graph);
    assert!(!kt_live.unread_locals.is_empty() && !kt_live.dead_stores.is_empty());
    let kt_reach = kt_fb.reachability(&kt_graph);
    assert!(!kt_reach.blocks.is_empty() && !kt_reach.exprs.is_empty());
}

#[test]
fn body_flow_graph_body_cfg_and_kotlin_body_cfg_cover_all_body_shapes() {
    let java_src = r#"
abstract class C {
    static { int s = 1; }
    { int i = 2; }
    int field;
    C(int v) { this.field = v; }
    abstract void abs();
    interface R { int run(); }
    int withLambdaAndAnon() {
        R lam = () -> 42;
        R anon = new R() { public int run() { return 7; } };
        return lam.run() + anon.run();
    }
}
"#;
    let (mut db, sf) = TestDb::single_java(java_src);
    db.seal_workspace();

    let (mut saw_anon, mut saw_lambda, mut saw_init) = (false, false, false);
    for func in file_functions(db.db(), sf) {
        let g1 = body_flow_graph(db.db(), func).unwrap();
        let g2 = body_flow_graph(db.db(), func).unwrap();
        assert!(Arc::ptr_eq(&g1, &g2));
        let bwsm = function_body(db.db(), func);
        let infer = inference(db.db(), func);
        assert_eq!(*g1, body_cfg(db.db(), func, sf, &bwsm, &infer));
        saw_anon |= func.inner_class(db.db()).is_some();
        saw_lambda |= !g1.nested.is_empty();
        saw_init |= is_initializer(db.db(), func);
    }
    assert!(saw_anon && saw_lambda && saw_init);

    let abs_cfg = body_flow_graph(db.db(), find_java_func(&db, sf, ".abs")).unwrap();
    assert_eq!(abs_cfg.blocks.len(), 2);
    assert!(abs_cfg.reaches_body_end());

    let kt_src = r#"
class Box { operator fun plusAssign(n: Int) {} }
interface KI { fun bodyless() }
class K(val seed: Int) {
    init { val a = seed }
    constructor() : this(1)
    fun withObjectsAndCompound(): Int {
        var counter = 1
        counter += 2
        val box = Box()
        box += 1
        val fn = { counter }
        val invoked = fn()
        val obj = object { fun inner(): Int = 9 }
        return invoked + obj.inner()
    }
}
"#;
    let (mut kt_db, kt_sf) = TestDb::single_kotlin(kt_src);
    kt_db.seal_workspace();

    let (mut saw_class_init, mut saw_obj_method) = (false, false);
    for func in file_functions(kt_db.db(), kt_sf) {
        let g = body_flow_graph(kt_db.db(), func).unwrap();
        let bwsm = function_body(kt_db.db(), func);
        let infer = inference(kt_db.db(), func);
        assert_eq!(*g, body_cfg(kt_db.db(), func, kt_sf, &bwsm, &infer));
        saw_class_init |= func.owner(kt_db.db()) == BodyOwner::ClassInit;
        saw_obj_method |= func.inner_class(kt_db.db()).is_some();
    }
    assert!(saw_class_init && saw_obj_method);

    let bodyless_kt =
        body_flow_graph(kt_db.db(), find_kotlin_func(&kt_db, kt_sf, ".bodyless")).unwrap();
    assert_eq!(bodyless_kt.blocks.len(), 2);
    assert!(bodyless_kt.reaches_body_end());

    let target = find_kotlin_func(&kt_db, kt_sf, ".withObjectsAndCompound");
    let bwsm = function_body(kt_db.db(), target);
    let infer = inference(kt_db.db(), target);
    let skeleton = flow_skeleton(kt_db.db(), target);
    let value_callees: FxHashMap<_, _> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(expr, _)| {
            let DefKind::Local {
                body_owner,
                binding,
            } = infer.value_callee(expr)?.kind
            else {
                return None;
            };
            (body_owner == target && !bwsm.source_map.is_kotlin_local_function(binding))
                .then_some((expr, binding))
        })
        .collect();
    assert!(
        !value_callees.is_empty(),
        "expected value callee for `fn()`"
    );

    let direct_cfg = kotlin_body_cfg(&bwsm, &infer, &KotlinInputs { value_callees }, &skeleton);
    assert_eq!(direct_cfg, *body_flow_graph(kt_db.db(), target).unwrap());

    let writes_of = |name: &str| -> usize {
        direct_cfg
            .blocks
            .iter()
            .flat_map(|(_, block)| block.ops.iter())
            .filter(|op| matches!(op, CfgOp::Write(b, _) if bwsm.body.bindings[*b].name == name))
            .count()
    };
    assert_eq!(writes_of("counter"), 2);
    assert_eq!(writes_of("box"), 1);
}

#[test]
fn java_flow_diagnostics_covers_reachability_returns_da_finals_captures_and_control_flow() {
    let src = r#"
class C {
    interface R { int get(); }
    final int missingField;
    static { throw new RuntimeException(); }

    int unreachableAndReturn(boolean c) {
        if (c) { return 1; int dead = 2; }
    }

    int daAndFinals(boolean c, final int p) {
        p = 1;
        int uninit;
        final int initFinal = 1; initFinal = 2;
        final int blankBranch; if (c) { blankBranch = 1; } blankBranch = 2;
        final int blankLoop; while (c) { blankLoop = 1; }
        return uninit;
    }

    int captures(Object o) {
        int lamCap = 1; lamCap = 2;
        R lam = () -> lamCap;
        int anonCap = 1; anonCap = 2;
        R anon = new R() { public int get() { return anonCap; } };
        int guardCap = 1; guardCap = 2;
        int sw = switch (o) {
            case String s when guardCap > 0 -> 1;
            default -> 0;
        };
        return lam.get() + anon.get() + sw;
    }

    int finallyAbrupt(boolean c) {
        while (c) { try { if (c) break; } finally { continue; } }
        while (c) { try { if (c) continue; } finally { break; } }
        try { return 1; } finally { return 2; }
    }

    int labeledLoops(boolean c) {
        int assigned;
        outer: while (true) { assigned = 1; break outer; }
        inner: while (c) { continue inner; int unreachableInLoop = 3; }
        return assigned;
    }
}
"#;
    let (mut db, sf) = TestDb::single_java(src);
    enable_specific_diagnostics(&mut db, &[DiagnosticKind::FinallyCannotComplete]);
    db.seal_workspace();

    let kinds = |name| diag_kinds(&flow_diagnostics(db.db(), find_java_func(&db, sf, name)));
    let ur = kinds(".unreachableAndReturn");
    assert!(ur.contains(&DiagnosticKind::UnreachableStatement));
    assert!(ur.contains(&DiagnosticKind::MissingReturnStatement));

    let df = kinds(".daAndFinals");
    for expected in [
        DiagnosticKind::FinalParameterAssignment,
        DiagnosticKind::AssignmentToFinal,
        DiagnosticKind::FinalVariableMightAlreadyBeAssigned,
        DiagnosticKind::FinalVariableAssignedInLoop,
        DiagnosticKind::VariableMightNotBeInitialized,
    ] {
        assert!(df.contains(&expected), "missing {expected:?} in {df:?}");
    }

    let cap_count = kinds(".captures")
        .into_iter()
        .filter(|&k| k == DiagnosticKind::NonEffectivelyFinalCapture)
        .count();
    assert_eq!(cap_count, 3);

    let fin_count = kinds(".finallyAbrupt")
        .into_iter()
        .filter(|&k| k == DiagnosticKind::FinallyCannotComplete)
        .count();
    assert_eq!(fin_count, 3);

    assert_eq!(
        kinds(".labeledLoops"),
        vec![DiagnosticKind::UnreachableStatement]
    );

    let file_diags = diag_kinds(&file_flow_diagnostics(db.db(), sf));
    assert!(file_diags.contains(&DiagnosticKind::FinalFieldNotInitializedInDefaultConstructor));
    assert!(file_diags.contains(&DiagnosticKind::InitializerCannotCompleteNormally));
}

#[test]
fn kotlin_flow_diagnostics_and_scripts_cover_jumps_da_val_reassignment_and_when() {
    let kt_src = r#"
fun takeLambda(block: () -> Unit) { block() }
fun unreachableAndReturn(c: Boolean): Int {
    if (c) { return 1; val dead = 2 }
}
fun daAndValReassign(c: Boolean): Int {
    val uninit: Int; if (c) { uninit = 1 }
    val fixed = 1; fixed = 2
    return uninit + fixed
}
fun nonLocalJumps(c: Boolean) {
    while (c) {
        takeLambda { break }
        takeLambda { continue }
        takeLambda { return }
    }
}
fun labeledLoops(c: Boolean) {
    outer@ while (c) {
        if (c) { break@outer; val deadBreak = 1 }
        continue@outer
    }
}
fun missingElseWhen(n: Int): Int {
    return when (n) { 1 -> 10 }
}
"#;
    let (mut db, kt_sf) = TestDb::single_kotlin(kt_src);
    let (kts_sf, _) = db.add_file_at(
        "build.kts",
        "fun init(): Int { val x: Int; val z = 1; z = 2; return x + z }\n",
        Language::KotlinScript,
    );
    let (clean_kts, _) = db.add_file_at("clean.kts", "val ok = 1 + 2\n", Language::KotlinScript);
    enable_specific_diagnostics(&mut db, &[DiagnosticKind::KUnreachableCode]);
    db.seal_workspace();

    let kinds = |name| {
        diag_kinds(&flow_diagnostics(
            db.db(),
            find_kotlin_func(&db, kt_sf, name),
        ))
    };
    let ur = kinds("unreachableAndReturn");
    assert!(ur.contains(&DiagnosticKind::KUnreachableCode));
    assert!(ur.contains(&DiagnosticKind::KNoReturnInFunctionWithBlockBody));

    let dv = kinds("daAndValReassign");
    assert!(dv.contains(&DiagnosticKind::KUninitializedVariable));
    assert!(dv.contains(&DiagnosticKind::KValReassignment));

    let jumps = kinds("nonLocalJumps");
    assert!(jumps.contains(&DiagnosticKind::KNonLocalBreakInNonInlineLambda));
    assert!(jumps.contains(&DiagnosticKind::KNonLocalContinueInNonInlineLambda));
    assert!(jumps.contains(&DiagnosticKind::KReturnNotAllowed));

    assert_eq!(
        kinds("labeledLoops"),
        vec![DiagnosticKind::KUnreachableCode]
    );
    assert_eq!(
        kinds("missingElseWhen"),
        vec![DiagnosticKind::KNoElseInWhen]
    );

    let kts_diags = diag_kinds(&file_flow_diagnostics(db.db(), kts_sf));
    assert!(kts_diags.contains(&DiagnosticKind::KUninitializedVariable));
    assert!(kts_diags.contains(&DiagnosticKind::KValReassignment));
    assert!(file_flow_diagnostics(db.db(), clean_kts).is_empty());
}

#[test]
fn empty_files_and_incremental_edits_clearing_and_introducing_diagnostics() {
    let mut db = TestDb::new();
    let (empty_java, _) = db.add_java("");
    let (empty_kt, _) = db.add_kotlin("");
    let (empty_kts, _) = db.add_file_at("empty.kts", "", Language::KotlinScript);
    let (java_sf, _) = db.add_java("class C { int f() { return 1; } }");
    let (kt_sf, _) = db.add_kotlin("fun f(): Int { return 1 }");
    db.seal_workspace();

    assert!(file_flow_diagnostics(db.db(), empty_java).is_empty());
    assert!(file_flow_diagnostics(db.db(), empty_kt).is_empty());
    assert!(file_flow_diagnostics(db.db(), empty_kts).is_empty());
    assert!(file_flow_diagnostics(db.db(), java_sf).is_empty());
    assert!(file_flow_diagnostics(db.db(), kt_sf).is_empty());

    db.set_file_text(
        java_sf,
        "class C { interface R { int get(); } int f() { int u; int c = 1; c = 2; R r = () -> c; return u + r.get(); int d = 0; } }",
    );
    let java_diags = diag_kinds(&file_flow_diagnostics(db.db(), java_sf));
    assert!(java_diags.contains(&DiagnosticKind::VariableMightNotBeInitialized));
    assert!(java_diags.contains(&DiagnosticKind::NonEffectivelyFinalCapture));
    assert!(java_diags.contains(&DiagnosticKind::UnreachableStatement));

    db.set_file_text(
        java_sf,
        "class C { interface R { int get(); } int f() { int u = 1; int c = 2; R r = () -> c; return u + r.get(); } }",
    );
    assert!(file_flow_diagnostics(db.db(), java_sf).is_empty());

    db.set_file_text(
        kt_sf,
        "fun f(c: Boolean): Int { val u: Int; val x = 1; x = 2; if (c) { return u + x } }",
    );
    let kt_diags = diag_kinds(&file_flow_diagnostics(db.db(), kt_sf));
    assert!(kt_diags.contains(&DiagnosticKind::KUninitializedVariable));
    assert!(kt_diags.contains(&DiagnosticKind::KValReassignment));
    assert!(kt_diags.contains(&DiagnosticKind::KNoReturnInFunctionWithBlockBody));

    db.set_file_text(
        kt_sf,
        "fun f(c: Boolean): Int { val x = if (c) 1 else 2; return x }",
    );
    assert!(file_flow_diagnostics(db.db(), kt_sf).is_empty());
}
