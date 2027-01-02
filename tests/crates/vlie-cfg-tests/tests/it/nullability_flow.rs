// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for [`nullability_flow`] and [`FlowNullability`] across Java and
//! Kotlin bodies.

use vlie_cfg_queries::{FlowNullability, nullability_flow};
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_hir_queries::{BindingId, Body, Expr, ExprId, FunctionLoc, function_body};
use vlie_salsa::SourceFile;
use vlie_test_mocks::TestDb;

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

#[test]
fn flow_nullability_lattice_laws_and_predicates() {
    use FlowNullability::{AlwaysNull, Bottom, NotNull, Nullable, Unknown};
    let all = [Bottom, NotNull, AlwaysNull, Unknown, Nullable];

    for a in all {
        // Idempotence and Bottom identity.
        assert_eq!(a.join(a), a);
        assert_eq!(Bottom.join(a), a);
        assert_eq!(a.join(Bottom), a);
        for b in all {
            // Commutativity.
            assert_eq!(a.join(b), b.join(a));
            for c in all {
                // Associativity.
                assert_eq!(a.join(b).join(c), a.join(b.join(c)));
            }
        }
    }

    assert_eq!(NotNull.join(AlwaysNull), Nullable);
    assert_eq!(NotNull.join(Unknown), Unknown);
    assert_eq!(Unknown.join(AlwaysNull), Nullable);
    assert_eq!(Unknown.join(Nullable), Nullable);

    assert!(!Bottom.can_be_null());
    assert!(!NotNull.can_be_null());
    assert!(AlwaysNull.can_be_null());
    assert!(Unknown.can_be_null());
    assert!(Nullable.can_be_null());

    assert!(NotNull.is_not_null());
    assert!(!Unknown.is_not_null());
    assert!(AlwaysNull.is_always_null());
    assert!(!Nullable.is_always_null());
}

#[test]
fn bodyless_declarations_return_empty_nullability_results() {
    let (java_db, java_sf) = TestDb::single_java("abstract class A { abstract void m(String s); }");
    let java_res = nullability_flow(java_db.db(), find_java_func(&java_db, java_sf, ".m"));
    assert!(java_res.use_nullability.is_empty());
    assert!(java_res.use_bindings.is_empty());

    let (kt_db, kt_sf) = TestDb::single_kotlin("interface I { fun m(s: String?) }");
    let kt_res = nullability_flow(kt_db.db(), find_kotlin_func(&kt_db, kt_sf, ".m"));
    assert!(kt_res.use_nullability.is_empty());
    assert!(kt_res.use_bindings.is_empty());
}

#[test]
fn java_nullability_flow_branches_loops_try_finally_and_lambdas() {
    let src = r#"
class C {
    interface R { void run(); }
    void useNotNull(Object o) {}
    void useAlwaysNull(Object o) {}
    void useMayBeNull(Object o) {}
    void work() {}
    String next() { return null; }

    void check(boolean cond, String param, Object obj) {
        String nonNull = "hello";
        useNotNull(nonNull);

        String alwaysNull = null;
        useAlwaysNull(alwaysNull);

        useMayBeNull(param);

        if (param != null) {
            useNotNull(param);
        } else {
            useAlwaysNull(param);
        }

        if (obj instanceof String) {
            useNotNull(obj);
        }

        String loopNull = "start";
        while (cond) {
            useMayBeNull(loopNull);
            loopNull = null;
        }

        String guardedLoop = param;
        while (guardedLoop != null) {
            useNotNull(guardedLoop);
            guardedLoop = next();
        }
        useAlwaysNull(guardedLoop);

        String tryAssigned = null;
        try {
            tryAssigned = "ok";
        } finally {
            useMayBeNull(tryAssigned);
        }

        String tryAlwaysNonNull = "ok";
        try {
            work();
        } finally {
            useNotNull(tryAlwaysNonNull);
        }

        if (param != null) {
            R r = () -> {
                useNotNull(param);
            };
        }

        String mutatedCapture = "ok";
        R r2 = () -> {
            useMayBeNull(mutatedCapture);
        };
        mutatedCapture = null;
    }
}
"#;
    let (db, sf) = TestDb::single_java(src);
    let func = find_java_func(&db, sf, ".check");
    let bwsm = function_body(db.db(), func);
    let res = nullability_flow(db.db(), func);

    let nn_args = marked_arg_exprs(&bwsm.body, "useNotNull");
    assert_eq!(nn_args.len(), 6, "expected 6 useNotNull sites");
    for (idx, &arg) in nn_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::NotNull),
            "Java useNotNull[{idx}] should be NotNull"
        );
        assert!(!res.can_be_null_at(arg));
        assert!(res.use_bindings.contains_key(&arg));
    }
    assert_eq!(
        res.use_bindings.get(&nn_args[0]),
        Some(&binding_by_name(&bwsm.body, "nonNull"))
    );

    let null_args = marked_arg_exprs(&bwsm.body, "useAlwaysNull");
    assert_eq!(null_args.len(), 3, "expected 3 useAlwaysNull sites");
    for (idx, &arg) in null_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::AlwaysNull),
            "Java useAlwaysNull[{idx}] should be AlwaysNull"
        );
        assert!(res.can_be_null_at(arg));
        assert!(res.use_bindings.contains_key(&arg));
    }

    let maybe_args = marked_arg_exprs(&bwsm.body, "useMayBeNull");
    assert_eq!(maybe_args.len(), 4, "expected 4 useMayBeNull sites");
    for (idx, &arg) in maybe_args.iter().enumerate() {
        assert!(
            res.can_be_null_at(arg),
            "Java useMayBeNull[{idx}] should allow null, got {:?}",
            res.at_use(arg)
        );
        assert!(res.use_bindings.contains_key(&arg));
    }
}

#[test]
fn kotlin_nullability_flow_narrowings_callbacks_and_capture_seeding() {
    let src = r#"
fun useNotNull(x: Any?) {}
fun useAlwaysNull(x: Any?) {}
fun useMayBeNull(x: Any?) {}
fun work() {}
fun invokeLater(block: () -> Unit) {}
inline fun <R> runNow(block: () -> R): R = block()

fun check(cond: Boolean, nonNullParam: String, nullableParam: String?, anyParam: Any?) {
    useNotNull(nonNullParam)
    useMayBeNull(nullableParam)

    if (nullableParam != null) {
        useNotNull(nullableParam)
    } else {
        useAlwaysNull(nullableParam)
    }

    if (anyParam is String) {
        useNotNull(anyParam)
    }

    if (anyParam !is String) {
        useMayBeNull(anyParam)
    } else {
        useNotNull(anyParam)
    }

    // Safe call narrows its tested receiver on the non-null path.
    val safeLen = nullableParam?.length
    // Elvis with a non-null fallback produces a non-null local.
    val elvisNonNull = nullableParam ?: "default"
    useNotNull(elvisNonNull)

    // Elvis fallback branch narrows the tested local to AlwaysNull.
    val elvisFallbackCheck = nullableParam ?: runNow {
        useAlwaysNull(nullableParam)
        "fb"
    }

    var asserted: String? = nullableParam
    asserted!!
    useNotNull(asserted)

    var loopVal: String? = "init"
    while (cond) {
        useMayBeNull(loopVal)
        loopVal = null
    }

    var tryVal: String? = null
    try {
        tryVal = "ok"
    } finally {
        useMayBeNull(tryVal)
    }

    val tryNonNull = "ok"
    try {
        work()
    } finally {
        useNotNull(tryNonNull)
    }

    // Single-write capture preserves narrowed state inside lambda.
    if (nullableParam != null) {
        val f = {
            useNotNull(nullableParam)
        }
    }

    // Conditionally-assigned local is effectively final (never reassigned)
    // but NOT single-write on every path, so lambda capture falls back to
    // declared nullability.
    var condAssigned: String?
    if (cond) {
        condAssigned = "ok"
        val fCond = {
            useMayBeNull(condAssigned)
        }
    }

    // Non-in-place lambda writing an enclosing mutable capture conservatively
    // invalidates the enclosing non-null state.
    var helperMutated: String? = "ok"
    invokeLater {
        helperMutated = null
    }
    useMayBeNull(helperMutated)

    // Lambda reading a mutable capture that is later reassigned to null must
    // treat the captured read as permitting null.
    var mutableCapture: String? = "ok"
    val f2 = {
        useMayBeNull(mutableCapture)
    }
    mutableCapture = null
}
"#;
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();
    let func = find_kotlin_func(&db, sf, "check");
    let bwsm = function_body(db.db(), func);
    let res = nullability_flow(db.db(), func);

    let nn_args = marked_arg_exprs(&bwsm.body, "useNotNull");
    assert_eq!(nn_args.len(), 8, "expected 8 Kotlin useNotNull sites");
    for (idx, &arg) in nn_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::NotNull),
            "Kotlin useNotNull[{idx}] should be NotNull"
        );
        assert!(!res.can_be_null_at(arg));
        assert!(res.use_bindings.contains_key(&arg));
    }

    let null_args = marked_arg_exprs(&bwsm.body, "useAlwaysNull");
    assert_eq!(null_args.len(), 2, "expected 2 Kotlin useAlwaysNull sites");
    for (idx, &arg) in null_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::AlwaysNull),
            "Kotlin useAlwaysNull[{idx}] should be AlwaysNull"
        );
        assert!(res.can_be_null_at(arg));
    }

    let maybe_args = marked_arg_exprs(&bwsm.body, "useMayBeNull");
    assert_eq!(maybe_args.len(), 7, "expected 7 Kotlin useMayBeNull sites");
    for (idx, &arg) in maybe_args.iter().enumerate() {
        assert!(
            res.can_be_null_at(arg),
            "Kotlin useMayBeNull[{idx}] should allow null, got {:?}",
            res.at_use(arg)
        );
    }
}

#[test]
fn deep_elvis_chain_does_not_overflow_stack() {
    let mut chain = String::from("a");
    for _ in 0..300 {
        chain.push_str(" ?: a");
    }
    chain.push_str(" ?: \"end\"");
    let src =
        format!("fun use(x: Any?) {{}}\nfun deep(a: String?) {{ val r = {chain}; use(r) }}\n");
    let (db, sf) = TestDb::single_kotlin(&src);
    let func = find_kotlin_func(&db, sf, "deep");
    let bwsm = function_body(db.db(), func);
    let res = nullability_flow(db.db(), func);
    let use_arg = marked_arg_exprs(&bwsm.body, "use")[0];
    assert_eq!(res.at_use(use_arg), Some(FlowNullability::NotNull));
}

#[test]
fn nullability_flow_recomputes_on_java_and_kotlin_edits() {
    let (mut java_db, java_sf) = TestDb::single_java(
        r#"
class C {
    void use(Object o) {}
    void f() { String s = "ok"; use(s); }
}
"#,
    );
    {
        let func = find_java_func(&java_db, java_sf, ".f");
        let bwsm = function_body(java_db.db(), func);
        let res = nullability_flow(java_db.db(), func);
        let arg = marked_arg_exprs(&bwsm.body, "use")[0];
        assert_eq!(res.at_use(arg), Some(FlowNullability::NotNull));
    }
    java_db.set_file_text(
        java_sf,
        r#"
class C {
    void use(Object o) {}
    void f() { String s = null; use(s); }
}
"#,
    );
    {
        let func = find_java_func(&java_db, java_sf, ".f");
        let bwsm = function_body(java_db.db(), func);
        let res = nullability_flow(java_db.db(), func);
        let arg = marked_arg_exprs(&bwsm.body, "use")[0];
        assert_eq!(res.at_use(arg), Some(FlowNullability::AlwaysNull));
    }

    let (mut kt_db, kt_sf) = TestDb::single_kotlin(
        r#"
fun use(x: Any?) {}
fun f(s: String?) { if (s != null) { use(s) } }
"#,
    );
    {
        let func = find_kotlin_func(&kt_db, kt_sf, "f");
        let bwsm = function_body(kt_db.db(), func);
        let res = nullability_flow(kt_db.db(), func);
        let arg = marked_arg_exprs(&bwsm.body, "use")[0];
        assert_eq!(res.at_use(arg), Some(FlowNullability::NotNull));
    }
    kt_db.set_file_text(
        kt_sf,
        r#"
fun use(x: Any?) {}
fun f(s: String?) { if (s == null) { use(s) } }
"#,
    );
    {
        let func = find_kotlin_func(&kt_db, kt_sf, "f");
        let bwsm = function_body(kt_db.db(), func);
        let res = nullability_flow(kt_db.db(), func);
        let arg = marked_arg_exprs(&bwsm.body, "use")[0];
        assert_eq!(res.at_use(arg), Some(FlowNullability::AlwaysNull));
    }
}

#[test]
fn mid_block_null_write_before_throw_is_visible_in_catch() {
    let (db, sf) = TestDb::single_java(
        r#"
class C {
    void mayThrow() throws Exception {}
    void use(Object o) {}
    void f() {
        String s = "ok";
        try {
            s = null;
            mayThrow();
            s = "restored";
        } catch (Exception e) {
            use(s);
        }
    }
}
"#,
    );
    let func = find_java_func(&db, sf, ".f");
    let bwsm = function_body(db.db(), func);
    let res = nullability_flow(db.db(), func);
    let arg = marked_arg_exprs(&bwsm.body, "use")[0];
    assert_ne!(
        res.at_use(arg),
        Some(FlowNullability::NotNull),
        "mid-block null assignment before throwing call must reach catch handler"
    );
}
