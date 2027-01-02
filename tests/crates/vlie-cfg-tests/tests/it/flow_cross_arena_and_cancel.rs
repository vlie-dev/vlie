// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests for bound-aware Kotlin type parameters and edge-sensitive
//! Elvis in [`nullability_flow`], cross-arena `BindingId` collision isolation
//! (`#2567`) across `nullability_flow`, `try_resources`, and
//! `collection_mutation_analysis`, and Salsa cancellation across tracked flow
//! queries.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};

use salsa::Database as _;
use vlie_cfg_queries::{
    CollectionKind, FlowNullability, body_flow_graph, collection_mutation_analysis,
    file_flow_diagnostics, flow_diagnostics, not_effectively_final_locals, nullability_flow,
    single_write_analysis,
};
use vlie_core::{KotlinFeatures, TargetVersions};
use vlie_diagnostics::{DiagnosticKind, Severity};
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_hir_queries::{
    BindingId, Body, Expr, ExprId, FunctionLoc, InnerClass, ItemLoc, TypeRefSource, function_body,
    inner_class_bodies,
};
use vlie_salsa::{
    CallCancellation, DiagnosticsConfig, LanguageVersions, SourceFile, TestDb, VlieDatabase,
};

const JAVA_LANG_AND_UTIL_STUBS: &str = r#"
package java.lang;
public class Object {}
public final class String { public int length() { return 0; } }
public interface Runnable { void run(); }
public interface AutoCloseable { void close() throws Exception; }
"#;

const JAVA_UTIL_LIST_STUBS: &str = r#"
package java.util;
public interface Collection<E> { int size(); boolean add(E e); }
public interface List<E> extends Collection<E> { E get(int index); }
public class ArrayList<E> implements List<E> {
    public int size() { return 0; }
    public boolean add(E e) { return true; }
    public E get(int index) { return null; }
}
"#;

fn find_java_func<'db>(db: &'db TestDb, sf: SourceFile, suffix: &str) -> FunctionLoc<'db> {
    let funcs = collect_java_functions(db, sf);
    funcs
        .iter()
        .find(|(label, _)| label.ends_with(suffix))
        .map(|(_, loc)| *loc)
        .unwrap_or_else(|| {
            let labels: Vec<_> = funcs.iter().map(|(l, _)| l.as_str()).collect();
            panic!("Java function `{suffix}` not found in {labels:?}");
        })
}

fn find_kotlin_func<'db>(db: &'db TestDb, sf: SourceFile, suffix: &str) -> FunctionLoc<'db> {
    let funcs = collect_kotlin_functions(db, sf);
    funcs
        .iter()
        .find(|(label, _)| label.ends_with(suffix))
        .map(|(_, loc)| *loc)
        .unwrap_or_else(|| {
            let labels: Vec<_> = funcs.iter().map(|(l, _)| l.as_str()).collect();
            panic!("Kotlin function `{suffix}` not found in {labels:?}");
        })
}

fn binding_by_name<'db>(body: &Body<'db>, name: &str) -> BindingId<'db> {
    body.bindings
        .iter()
        .find(|(_, data)| data.name.as_str() == name)
        .map(|(id, _)| id)
        .unwrap_or_else(|| panic!("binding `{name}` not found"))
}

fn marked_arg_exprs<'db>(body: &Body<'db>, mark_name: &str) -> Vec<ExprId<'db>> {
    body.exprs
        .iter()
        .filter_map(|(_, expr)| {
            let Expr::Call {
                method_name, args, ..
            } = expr
            else {
                return None;
            };
            (method_name.as_str() == mark_name).then(|| args.first().copied())?
        })
        .collect()
}

fn enable_diagnostics(db: &mut TestDb, kinds: &[DiagnosticKind]) {
    let overrides: BTreeMap<String, Severity> = kinds
        .iter()
        .map(|k| (k.code().to_owned(), k.default_severity()))
        .collect();
    let cfg = DiagnosticsConfig::new(
        db.db(),
        BTreeSet::new(),
        BTreeSet::new(),
        overrides,
        BTreeMap::new(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(cfg);
}

// ── 1. Bound-aware Kotlin type parameters, DNN (`T & Any`), recovery & nested ─

#[test]
fn kotlin_bound_aware_type_parameters_and_definitely_non_null_in_nullability_flow() {
    let src = r#"
fun use(x: Any?) {}
sealed class Outer { class Sub : Outer() }

inline fun <reified T : Any> boundedNonNull(p: T, x: Any?, y: Any?) {
    val local: T = p; use(p); use(local)
    if (x is T) { use(x) }
    if (y !is T) { return }
    use(y)
}
inline fun <reified T> unboundedTypeParam(p: T, x: Any?) {
    val local: T = p; use(p); use(local)
    if (x is T) { use(x) }
}
inline fun <reified T : Any?> nullableBoundTypeParam(p: T, x: Any?) {
    val local: T = p; use(p); use(local)
    if (x is T) { use(x) }
}
fun <T> useDnn(x: T & Any) {
    val local: T & Any = x; use(x); use(local)
}
fun recoveryAndNested(x: Any?, o: Outer?) {
    if (x is Missing?) { use(x) }
    if (x is Missing) { use(x) }
    if (o is Sub?) { use(o) }
    if (o is Sub) { use(o) }
}
"#;
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();
    let versions = TargetVersions {
        kotlin_features: KotlinFeatures::default()
            .with("ContextSensitiveResolutionUsingExpectedType", true),
        ..TargetVersions::default()
    };
    let lv = LanguageVersions::new(db.db(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(lv);

    // `<reified T : Any>`: parameter, local, `x is T`, and post-`!is T` guard are `NotNull`.
    let bounded = find_kotlin_func(&db, sf, "boundedNonNull");
    let bounded_bwsm = function_body(db.db(), bounded);
    let bounded_res = nullability_flow(db.db(), bounded);
    let bounded_args = marked_arg_exprs(&bounded_bwsm.body, "use");
    assert_eq!(bounded_args.len(), 4);
    for (idx, &arg) in bounded_args.iter().enumerate() {
        assert_eq!(
            bounded_res.at_use(arg),
            Some(FlowNullability::NotNull),
            "`<reified T : Any>` site {idx} must be NotNull"
        );
    }

    // Unbounded `<reified T>` and `<reified T : Any?>`: parameter, local, and `x is T` stay nullable.
    for fn_name in ["unboundedTypeParam", "nullableBoundTypeParam"] {
        let func = find_kotlin_func(&db, sf, fn_name);
        let bwsm = function_body(db.db(), func);
        let res = nullability_flow(db.db(), func);
        let args = marked_arg_exprs(&bwsm.body, "use");
        assert_eq!(args.len(), 3, "{fn_name}");
        for (idx, &arg) in args.iter().enumerate() {
            assert!(
                res.can_be_null_at(arg),
                "{fn_name} site {idx} must allow null, got {:?}",
                res.at_use(arg)
            );
        }
    }

    // Definitely non-null `T & Any`: parameter and local are `NotNull`.
    let dnn = find_kotlin_func(&db, sf, "useDnn");
    let dnn_bwsm = function_body(db.db(), dnn);
    let dnn_res = nullability_flow(db.db(), dnn);
    let dnn_args = marked_arg_exprs(&dnn_bwsm.body, "use");
    assert_eq!(dnn_args.len(), 2);
    for (idx, &arg) in dnn_args.iter().enumerate() {
        assert_eq!(
            dnn_res.at_use(arg),
            Some(FlowNullability::NotNull),
            "`T & Any` site {idx} must be NotNull"
        );
    }

    // Unresolved recovery (`Missing?`, `Missing`) and contextual nullable nested (`Sub?`) stay nullable;
    // contextual non-null nested (`Sub`) proves `NotNull`.
    let rec = find_kotlin_func(&db, sf, "recoveryAndNested");
    let rec_bwsm = function_body(db.db(), rec);
    let rec_res = nullability_flow(db.db(), rec);
    let rec_args = marked_arg_exprs(&rec_bwsm.body, "use");
    assert_eq!(rec_args.len(), 4);
    assert_eq!(rec_res.at_use(rec_args[0]), Some(FlowNullability::Nullable));
    assert_eq!(rec_res.at_use(rec_args[1]), Some(FlowNullability::Nullable));
    assert_eq!(rec_res.at_use(rec_args[2]), Some(FlowNullability::Nullable));
    assert_eq!(rec_res.at_use(rec_args[3]), Some(FlowNullability::NotNull));

    // Verify `resolve_tested_type` itself preserves `Nullability::Nullable` on `Sub?`.
    let rec_infer = vlie_inference_bodies::inference(db.db(), rec);
    let type_checks: Vec<_> = rec_bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| matches!(e, Expr::TypeCheck { .. }).then_some(id))
        .collect();
    assert_eq!(type_checks.len(), 4);
    let sub_nullable = rec_infer
        .type_ref_resolution(&TypeRefSource::TypeCheck {
            expr: type_checks[2],
        })
        .expect("contextual `Sub?` must resolve");
    let sub_non_null = rec_infer
        .type_ref_resolution(&TypeRefSource::TypeCheck {
            expr: type_checks[3],
        })
        .expect("contextual `Sub` must resolve");
    assert_eq!(
        sub_nullable.nullability(db.db()),
        vlie_type_model::Nullability::Nullable
    );
    assert_eq!(
        sub_non_null.nullability(db.db()),
        vlie_type_model::Nullability::NotNull
    );
}

// ── 2. Edge-sensitive Elvis narrowing & restoration in `nullability_flow` ────

#[test]
fn kotlin_edge_sensitive_elvis_narrows_fallback_and_restores_state() {
    let src = r#"
fun use(x: Any?) {}
fun fallbackUse(x: Any?): String = "ok"

fun elvisEdgeSensitive(x: String?) {
    val selfFallback = x ?: x
    use(selfFallback)

    val alwaysNull: String? = null
    val alwaysNullSelf = alwaysNull ?: alwaysNull
    use(alwaysNullSelf)

    val nestedOk = x ?: (x ?: "ok")
    use(nestedOk)

    // Evaluating the nested Elvis fallback must restore `x` back to Nullable.
    use(x)

    val chainedNull = null ?: "ok"
    use(chainedNull)

    val directFallback = x ?: fallbackUse(x)
    use(directFallback)

    val fallbackBlock = x ?: if (x == null) {
        use(x)
        "ok"
    } else {
        "never"
    }
    use(fallbackBlock)
}
"#;
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();
    let versions = TargetVersions {
        kotlin_features: KotlinFeatures::default()
            .with("ContextSensitiveResolutionUsingExpectedType", true),
        ..TargetVersions::default()
    };
    let lv = LanguageVersions::new(db.db(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(lv);

    let func = find_kotlin_func(&db, sf, "elvisEdgeSensitive");
    let bwsm = function_body(db.db(), func);
    let res = nullability_flow(db.db(), func);
    let args = marked_arg_exprs(&bwsm.body, "use");
    assert_eq!(args.len(), 8);
    let fallback_args = marked_arg_exprs(&bwsm.body, "fallbackUse");
    assert_eq!(fallback_args.len(), 1);

    // 0: `x ?: x` on Nullable `x` -> `NotNull.join(AlwaysNull)` = `Nullable`.
    assert_eq!(res.at_use(args[0]), Some(FlowNullability::Nullable));
    // 1: `alwaysNull ?: alwaysNull` -> `AlwaysNull`.
    assert_eq!(res.at_use(args[1]), Some(FlowNullability::AlwaysNull));
    // 2: `x ?: (x ?: "ok")` -> inner `x` is narrowed to `AlwaysNull`, picks `"ok"` -> `NotNull`.
    assert_eq!(res.at_use(args[2]), Some(FlowNullability::NotNull));
    // 3: `x` after Elvis must remain `Nullable` (override restored).
    assert_eq!(res.at_use(args[3]), Some(FlowNullability::Nullable));
    // 4: `null ?: "ok"` -> `NotNull`.
    assert_eq!(res.at_use(args[4]), Some(FlowNullability::NotNull));
    // Direct Elvis fallback edge narrows `x` to `AlwaysNull` without an explicit `if (x == null)`.
    assert_eq!(
        res.at_use(fallback_args[0]),
        Some(FlowNullability::AlwaysNull)
    );
    // 5: `directFallback` -> `NotNull`.
    assert_eq!(res.at_use(args[5]), Some(FlowNullability::NotNull));
    // 6: `use(x)` inside Elvis fallback branch observes `AlwaysNull`.
    assert_eq!(res.at_use(args[6]), Some(FlowNullability::AlwaysNull));
    // 7: `fallbackBlock` (both arms of `if` return String literals) -> `NotNull`.
    assert_eq!(res.at_use(args[7]), Some(FlowNullability::NotNull));
}

// ── 3. `#2567` cross-arena `BindingId` collision negatives ───────────────────

#[test]
fn cross_arena_binding_id_collision_does_not_bleed_in_nullability_flow() {
    let src = r#"
class NullabilityCollision {
    void use(Object o) {}

    void outerNullInnerNotNull() {
        String a = null;
        class Local {
            void inner() {
                String b = "ok";
                if (a == null) {
                    use(b);
                }
                use(a);
            }
        }
        new Local().inner();
        use(a);
    }

    void outerNotNullInnerNull() {
        String a = "ok";
        Runnable r = new Runnable() {
            public void run() {
                String b = null;
                if (a != null) {
                    use(b);
                }
                use(a);
            }
        };
        r.run();
        use(a);
    }
}
"#;
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_AND_UTIL_STUBS);
    let (sf, _) = db.add_java(src);
    db.seal_workspace();

    // Case 1: outer `a = null` (`BindingId(0)`) vs local class `b = "ok"` (`BindingId(0)`).
    let outer1 = find_java_func(&db, sf, ".outerNullInnerNotNull");
    let outer1_bwsm = function_body(db.db(), outer1);
    let outer1_a = binding_by_name(&outer1_bwsm.body, "a");
    let inner1 = inner_class_bodies(db.db(), outer1, InnerClass::Local(0))
        .into_iter()
        .find(|&m| {
            function_body(db.db(), m)
                .body
                .bindings
                .iter()
                .any(|(_, d)| d.name.as_str() == "b")
        })
        .expect("Local.inner() body");
    let inner1_bwsm = function_body(db.db(), inner1);
    let inner1_b = binding_by_name(&inner1_bwsm.body, "b");
    assert_eq!(
        outer1_a.into_raw(),
        inner1_b.into_raw(),
        "test requires colliding raw BindingId indices across arenas"
    );

    let outer1_res = nullability_flow(db.db(), outer1);
    let outer1_args = marked_arg_exprs(&outer1_bwsm.body, "use");
    assert_eq!(outer1_args.len(), 1);
    assert_eq!(
        outer1_res.at_use(outer1_args[0]),
        Some(FlowNullability::AlwaysNull)
    );
    assert_eq!(
        outer1_res.use_bindings.get(&outer1_args[0]),
        Some(&outer1_a)
    );

    let inner1_res = nullability_flow(db.db(), inner1);
    let inner1_args = marked_arg_exprs(&inner1_bwsm.body, "use");
    assert_eq!(inner1_args.len(), 2);
    // `use(b)` inside `if (a == null)` must stay `NotNull` and map to `inner1_b`.
    assert_eq!(
        inner1_res.at_use(inner1_args[0]),
        Some(FlowNullability::NotNull)
    );
    assert_eq!(
        inner1_res.use_bindings.get(&inner1_args[0]),
        Some(&inner1_b)
    );
    // `use(a)` refers to captured outer `a`, not inner `b`, so inner's maps exclude it.
    assert_eq!(inner1_res.at_use(inner1_args[1]), None);
    assert_eq!(inner1_res.use_bindings.get(&inner1_args[1]), None);

    // Case 2: outer `a = "ok"` (`BindingId(0)`) vs anonymous class `b = null` (`BindingId(0)`).
    let outer2 = find_java_func(&db, sf, ".outerNotNullInnerNull");
    let outer2_bwsm = function_body(db.db(), outer2);
    let outer2_a = binding_by_name(&outer2_bwsm.body, "a");
    let anon_methods = inner_class_bodies(db.db(), outer2, InnerClass::Anonymous(0));
    assert_eq!(anon_methods.len(), 1);
    let inner2 = anon_methods[0];
    let inner2_bwsm = function_body(db.db(), inner2);
    let inner2_b = binding_by_name(&inner2_bwsm.body, "b");
    assert_eq!(outer2_a.into_raw(), inner2_b.into_raw());

    let outer2_res = nullability_flow(db.db(), outer2);
    let outer2_args = marked_arg_exprs(&outer2_bwsm.body, "use");
    assert_eq!(outer2_args.len(), 1);
    assert_eq!(
        outer2_res.at_use(outer2_args[0]),
        Some(FlowNullability::NotNull)
    );
    assert_eq!(
        outer2_res.use_bindings.get(&outer2_args[0]),
        Some(&outer2_a)
    );

    let inner2_res = nullability_flow(db.db(), inner2);
    let inner2_args = marked_arg_exprs(&inner2_bwsm.body, "use");
    assert_eq!(inner2_args.len(), 2);
    // `use(b)` inside `if (a != null)` must stay `AlwaysNull`.
    assert_eq!(
        inner2_res.at_use(inner2_args[0]),
        Some(FlowNullability::AlwaysNull)
    );
    assert_eq!(
        inner2_res.use_bindings.get(&inner2_args[0]),
        Some(&inner2_b)
    );
    assert_eq!(inner2_res.at_use(inner2_args[1]), None);
    assert_eq!(inner2_res.use_bindings.get(&inner2_args[1]), None);
}

#[test]
fn cross_arena_binding_id_collision_does_not_bleed_in_try_resources() {
    let src = r#"
class Res implements AutoCloseable {
    public void close() {}
    void use() {}
}

class TryCollision {
    void outerDeclaredResourceClean() {
        try (Res r = new Res()) {
            r.use();
            class Local {
                void work() {
                    Res other = new Res();
                    other.close();
                    other = new Res();
                }
            }
            Runnable anon = new Runnable() {
                public void run() {
                    Res other = new Res();
                    other.close();
                    other = new Res();
                }
            };
            new Local().work();
            anon.run();
        }
    }

    void outerExprResourceClean() {
        Res r = new Res();
        try (r) {
            r.use();
            class Local {
                void work() {
                    Res other = new Res();
                    other.close();
                    other = new Res();
                }
            }
            Runnable anon = new Runnable() {
                public void run() {
                    Res other = new Res();
                    other.close();
                    other = new Res();
                }
            };
            new Local().work();
            anon.run();
        }
    }

    void outerExplicitCloseInInnerClass() {
        try (Res r = new Res()) {
            Runnable anon = new Runnable() {
                public void run() {
                    r.close();
                }
            };
            anon.run();
        }
    }
}
"#;
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_AND_UTIL_STUBS);
    let (sf, _) = db.add_java(src);
    db.seal_workspace();
    enable_diagnostics(
        &mut db,
        &[
            DiagnosticKind::ExplicitCloseOfTryResource,
            DiagnosticKind::UnusedTryResource,
        ],
    );

    // Confirm raw `BindingId` collision between outer `r` and inner `other`.
    for outer_name in [".outerDeclaredResourceClean", ".outerExprResourceClean"] {
        let outer = find_java_func(&db, sf, outer_name);
        let outer_r = binding_by_name(&function_body(db.db(), outer).body, "r");
        for class in [InnerClass::Local(0), InnerClass::Anonymous(0)] {
            let inner = inner_class_bodies(db.db(), outer, class)[0];
            let inner_other = binding_by_name(&function_body(db.db(), inner).body, "other");
            assert_eq!(
                outer_r.into_raw(),
                inner_other.into_raw(),
                "{outer_name} {class:?}"
            );
            let inner_diags = flow_diagnostics(db.db(), inner);
            assert!(
                inner_diags.iter().all(|d| !matches!(
                    d.kind,
                    DiagnosticKind::ExplicitCloseOfTryResource
                        | DiagnosticKind::TryResourceNotEffectivelyFinal
                )),
                "{outer_name} {class:?} must not falsely report J32003/J21010: {inner_diags:?}"
            );
        }
        let outer_diags = flow_diagnostics(db.db(), outer);
        assert!(
            outer_diags.iter().all(|d| !matches!(
                d.kind,
                DiagnosticKind::ExplicitCloseOfTryResource
                    | DiagnosticKind::TryResourceNotEffectivelyFinal
                    | DiagnosticKind::UnusedTryResource
            )),
            "{outer_name} must not falsely report try-resource diagnostics: {outer_diags:?}"
        );
    }

    // Positive control: actually closing outer's captured `r` inside anonymous class fires J32003.
    let positive = find_java_func(&db, sf, ".outerExplicitCloseInInnerClass");
    let pos_anon = inner_class_bodies(db.db(), positive, InnerClass::Anonymous(0))[0];
    let pos_diags = flow_diagnostics(db.db(), pos_anon);
    assert!(
        pos_diags
            .iter()
            .any(|d| d.kind == DiagnosticKind::ExplicitCloseOfTryResource),
        "closing captured outer resource must emit J32003, got {pos_diags:?}"
    );
}

#[test]
fn cross_arena_binding_id_collision_does_not_bleed_in_collection_mutation() {
    let src = r#"
import java.util.ArrayList;
import java.util.List;

class CollectionCollision {
    void outerClean() {
        List<String> list = new ArrayList<>();
        list.size();
        class Local {
            void mutateOwn() {
                List<String> other = new ArrayList<>();
                other.add("local");
            }
        }
        Runnable anon = new Runnable() {
            public void run() {
                List<String> other = new ArrayList<>();
                other.add("anon");
            }
        };
        new Local().mutateOwn();
        anon.run();
    }

    void outerMutatedFromInner() {
        List<String> list = new ArrayList<>();
        class Local {
            void mutateCaptured() {
                list.add("captured");
            }
        }
        new Local().mutateCaptured();
    }
}
"#;
    let mut db = TestDb::new();
    db.add_java(JAVA_LANG_AND_UTIL_STUBS);
    db.add_java(JAVA_UTIL_LIST_STUBS);
    let (sf, _) = db.add_java(src);
    db.seal_workspace();

    let clean = find_java_func(&db, sf, ".outerClean");
    let clean_list = binding_by_name(&function_body(db.db(), clean).body, "list");
    for class in [InnerClass::Local(0), InnerClass::Anonymous(0)] {
        let inner = inner_class_bodies(db.db(), clean, class)[0];
        let inner_other = binding_by_name(&function_body(db.db(), inner).body, "other");
        assert_eq!(clean_list.into_raw(), inner_other.into_raw(), "{class:?}");
        let inner_res = collection_mutation_analysis(db.db(), inner);
        assert!(
            inner_res.is_mutated(inner_other),
            "{class:?} own `other` must be mutated"
        );
    }

    let clean_res = collection_mutation_analysis(db.db(), clean);
    assert_eq!(
        clean_res.collection_locals.get(&clean_list),
        Some(&CollectionKind::List)
    );
    assert!(
        !clean_res.is_mutated(clean_list) && clean_res.is_read_only_candidate(clean_list),
        "inner class mutating its own BindingId(0) must not taint outer `list`: {clean_res:?}"
    );

    let mutated = find_java_func(&db, sf, ".outerMutatedFromInner");
    let mutated_list = binding_by_name(&function_body(db.db(), mutated).body, "list");
    let mutated_res = collection_mutation_analysis(db.db(), mutated);
    assert_eq!(
        mutated_res.collection_locals.get(&mutated_list),
        Some(&CollectionKind::List)
    );
    assert!(
        mutated_res.is_mutated(mutated_list) && !mutated_res.is_read_only_candidate(mutated_list),
        "actually mutating outer `list` from inner class must mark it mutated: {mutated_res:?}"
    );
}

// ── 4. Salsa cancellation coverage for tracked flow queries ──────────────────

const CANCEL_V1: &str = r#"
import java.util.ArrayList;
import java.util.List;

class CancelTarget {
    int target(boolean flag) {
        String s = flag ? "ok" : null;
        int x = 1;
        if (flag) { x = 2; }
        List<String> items = new ArrayList<>();
        items.add("a");
        if (s != null) { return x + s.length(); }
        return x;
    }
}
"#;

const CANCEL_V2: &str = r#"
import java.util.ArrayList;
import java.util.List;

class CancelTarget {
    int target(boolean flag) {
        String s = "always";
        int x = 1;
        List<String> items = new ArrayList<>();
        items.size();
        return x + s.length();
    }
}
"#;

fn run_flow_query_with<'db>(
    db: &'db VlieDatabase,
    sf: SourceFile,
    func: FunctionLoc<'db>,
    query_name: &str,
) {
    match query_name {
        "body_flow_graph" => {
            let graph = body_flow_graph(db, func).expect("body_flow_graph result");
            assert!(graph.blocks.len() >= 2);
        }
        "flow_diagnostics" => {
            let _ = flow_diagnostics(db, func);
        }
        "file_flow_diagnostics" => {
            let _ = file_flow_diagnostics(db, sf);
        }
        "not_effectively_final_locals" => {
            let _ = not_effectively_final_locals(db, func);
        }
        "single_write_analysis" => {
            let res = single_write_analysis(db, func);
            assert!(!res.single_write_locals.is_empty());
        }
        "collection_mutation_analysis" => {
            let res = collection_mutation_analysis(db, func);
            assert!(!res.collection_locals.is_empty());
        }
        "nullability_flow" => {
            let res = nullability_flow(db, func);
            assert!(!res.use_nullability.is_empty());
        }
        other => panic!("unknown flow query `{other}`"),
    }
}

fn run_flow_query(db: &VlieDatabase, sf: SourceFile, query_name: &str) {
    let file_id = sf.file_id(db);
    let func = FunctionLoc::of_member(db, file_id, ItemLoc::top_level(0), 0);
    run_flow_query_with(db, sf, func, query_name);
}

const ALL_FLOW_QUERIES: &[&str] = &[
    "body_flow_graph",
    "flow_diagnostics",
    "file_flow_diagnostics",
    "not_effectively_final_locals",
    "single_write_analysis",
    "collection_mutation_analysis",
    "nullability_flow",
];

#[test]
fn call_cancellation_interrupts_all_tracked_flow_queries() {
    for &query_name in ALL_FLOW_QUERIES {
        let mut db = TestDb::new();
        db.add_java(JAVA_LANG_AND_UTIL_STUBS);
        db.add_java(JAVA_UTIL_LIST_STUBS);
        let (sf, _) = db.add_java(CANCEL_V1);
        db.seal_workspace();

        let call = CallCancellation::default();
        {
            let snap = db.db().clone();
            call.attach(&snap);
            let func = FunctionLoc::of_member(&snap, sf.file_id(&snap), ItemLoc::top_level(0), 0);
            call.cancel();
            assert!(snap.cancellation_token().is_cancelled(), "{query_name}");
            let caught = salsa::Cancelled::catch(AssertUnwindSafe(|| {
                run_flow_query_with(&snap, sf, func, query_name);
            }));
            assert!(
                matches!(caught, Err(salsa::Cancelled::Local)),
                "{query_name}: expected Cancelled::Local, got {caught:?}"
            );
        }
        assert!(call.finish());
        assert_eq!(db.db().outstanding_snapshots(), 0);

        // Uncancelled owner database still computes the query cleanly.
        run_flow_query(db.db(), sf, query_name);
    }
}

#[test]
fn pending_write_cancels_all_tracked_flow_queries_and_recovers() {
    for &query_name in ALL_FLOW_QUERIES {
        let entered = Arc::new(Barrier::new(2));
        let cancel_flag_set = Arc::new(Barrier::new(2));
        let entered_hook = Arc::clone(&entered);
        let cancel_hook = Arc::clone(&cancel_flag_set);
        let armed = Arc::new(AtomicBool::new(false));
        let armed_cb = Arc::clone(&armed);
        let hooked = Arc::new(AtomicBool::new(false));
        let hooked_cb = Arc::clone(&hooked);
        let cancel_signaled = Arc::new(AtomicBool::new(false));
        let cancel_signaled_cb = Arc::clone(&cancel_signaled);

        let mut db = TestDb::with_event_hook(move |event| {
            if matches!(event.kind, salsa::EventKind::WillExecute { .. }) {
                if armed_cb.load(Ordering::Acquire) && !hooked_cb.swap(true, Ordering::AcqRel) {
                    entered_hook.wait();
                    cancel_hook.wait();
                }
            } else if matches!(event.kind, salsa::EventKind::DidSetCancellationFlag)
                && hooked_cb.load(Ordering::Acquire)
                && !cancel_signaled_cb.swap(true, Ordering::AcqRel)
            {
                cancel_hook.wait();
            }
        });
        db.add_java(JAVA_LANG_AND_UTIL_STUBS);
        db.add_java(JAVA_UTIL_LIST_STUBS);
        let (sf, _) = db.add_java(CANCEL_V1);
        db.seal_workspace();
        armed.store(true, Ordering::Release);

        let worker_db = db.db().clone();
        assert_eq!(db.db().outstanding_snapshots(), 1);
        let worker = std::thread::spawn(move || {
            salsa::Cancelled::catch(AssertUnwindSafe(|| {
                run_flow_query(&worker_db, sf, query_name);
            }))
        });

        entered.wait();
        db.set_file_text(sf, CANCEL_V2);

        let worker_result = worker.join().unwrap();
        assert!(
            matches!(worker_result, Err(salsa::Cancelled::PendingWrite)),
            "{query_name}: expected Cancelled::PendingWrite, got {worker_result:?}"
        );
        assert_eq!(db.db().outstanding_snapshots(), 0);

        // Verify the expected target function matches `ItemLoc::top_level(0), 0`
        // and the query succeeds on the updated revision.
        let target_func = find_java_func(&db, sf, ".target");
        assert_eq!(
            target_func,
            FunctionLoc::of_member(db.db(), sf.file_id(db.db()), ItemLoc::top_level(0), 0)
        );
        run_flow_query(db.db(), sf, query_name);
    }
}
