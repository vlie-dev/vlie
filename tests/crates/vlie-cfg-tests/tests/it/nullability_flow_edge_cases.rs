// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case tests for [`nullability_flow`], [`FlowNullability`], and
//! [`NullabilityFlowResult`] across Java, Kotlin, and KotlinScript.

use vlie_cfg_queries::{FlowNullability, NullabilityFlowResult, nullability_flow};
use vlie_core::Language;
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_hir_queries::{BindingId, Body, Expr, ExprId, FunctionLoc, function_body};
use vlie_salsa::{SourceFile, TestDb};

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
fn flow_nullability_truth_table_and_untracked_result_queries() {
    use FlowNullability::{AlwaysNull, Bottom, NotNull, Nullable, Unknown};

    let expected_table = [
        (Bottom, Bottom, Bottom),
        (Bottom, NotNull, NotNull),
        (Bottom, AlwaysNull, AlwaysNull),
        (Bottom, Unknown, Unknown),
        (Bottom, Nullable, Nullable),
        (NotNull, Bottom, NotNull),
        (NotNull, NotNull, NotNull),
        (NotNull, AlwaysNull, Nullable),
        (NotNull, Unknown, Unknown),
        (NotNull, Nullable, Nullable),
        (AlwaysNull, Bottom, AlwaysNull),
        (AlwaysNull, NotNull, Nullable),
        (AlwaysNull, AlwaysNull, AlwaysNull),
        (AlwaysNull, Unknown, Nullable),
        (AlwaysNull, Nullable, Nullable),
        (Unknown, Bottom, Unknown),
        (Unknown, NotNull, Unknown),
        (Unknown, AlwaysNull, Nullable),
        (Unknown, Unknown, Unknown),
        (Unknown, Nullable, Nullable),
        (Nullable, Bottom, Nullable),
        (Nullable, NotNull, Nullable),
        (Nullable, AlwaysNull, Nullable),
        (Nullable, Unknown, Nullable),
        (Nullable, Nullable, Nullable),
    ];
    for (a, b, expected) in expected_table {
        assert_eq!(a.join(b), expected, "{a:?}.join({b:?})");
    }

    for (val, nn, an, cbn) in [
        (Bottom, false, false, false),
        (NotNull, true, false, false),
        (AlwaysNull, false, true, true),
        (Unknown, false, false, true),
        (Nullable, false, false, true),
    ] {
        assert_eq!(val.is_not_null(), nn, "{val:?}.is_not_null()");
        assert_eq!(val.is_always_null(), an, "{val:?}.is_always_null()");
        assert_eq!(val.can_be_null(), cbn, "{val:?}.can_be_null()");
    }

    let default_res: NullabilityFlowResult<'_> = NullabilityFlowResult::default();
    assert!(default_res.use_nullability.is_empty());
    assert!(default_res.use_bindings.is_empty());

    let (db, sf) = TestDb::single_java(
        r#"
class C {
    void take(Object o) {}
    void zeroLocals() { take("literal"); }
    void withLocal(String s) { take("literal"); take(s); }
}
"#,
    );
    let zero_func = find_java_func(&db, sf, ".zeroLocals");
    let zero_bwsm = function_body(db.db(), zero_func);
    let zero_res = nullability_flow(db.db(), zero_func);
    assert!(zero_res.use_nullability.is_empty());
    let lit_arg = marked_arg_exprs(&zero_bwsm.body, "take")[0];
    assert_eq!(zero_res.at_use(lit_arg), None);
    assert!(!zero_res.can_be_null_at(lit_arg));

    let local_func = find_java_func(&db, sf, ".withLocal");
    let local_bwsm = function_body(db.db(), local_func);
    let local_res = nullability_flow(db.db(), local_func);
    let args = marked_arg_exprs(&local_bwsm.body, "take");
    assert_eq!(local_res.at_use(args[0]), None);
    assert!(!local_res.can_be_null_at(args[0]));
    assert!(local_res.at_use(args[1]).is_some());
    assert!(local_res.can_be_null_at(args[1]));
}

#[test]
fn java_compound_guards_negation_yoda_and_ternary() {
    let src = r"
class C {
    boolean checkNotNull(Object o) { return true; }
    void useNotNull(Object o) {}
    void useAlwaysNull(Object o) {}
    Object pickNotNull(Object o) { return o; }
    Object pickAlwaysNull(Object o) { return o; }

    void check(String x, String y, String z) {
        if (x != null && y != null) { useNotNull(x); useNotNull(y); }
        if (x != null && checkNotNull(x)) { useNotNull(x); }
        if (x == null || checkNotNull(x)) {}
        if (!(x == null)) { useNotNull(x); } else { useAlwaysNull(x); }
        if (!!(y != null)) { useNotNull(y); }
        if (null != z) { useNotNull(z); } else { useAlwaysNull(z); }
        if (null == y) { useAlwaysNull(y); } else { useNotNull(y); }
        Object tern = (x != null) ? pickNotNull(x) : pickAlwaysNull(x);
        if (x == null || y == null) { return; }
        useNotNull(x);
        useNotNull(y);
    }
}
";
    let (db, sf) = TestDb::single_java(src);
    let func = find_java_func(&db, sf, ".check");
    let bwsm = function_body(db.db(), func);
    let res = nullability_flow(db.db(), func);

    let nn_args = marked_arg_exprs(&bwsm.body, "useNotNull");
    assert_eq!(nn_args.len(), 9, "expected 9 useNotNull sites");
    for (idx, &arg) in nn_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::NotNull),
            "useNotNull[{idx}] should be NotNull"
        );
        assert!(!res.can_be_null_at(arg));
    }

    let check_nn_args = marked_arg_exprs(&bwsm.body, "checkNotNull");
    assert_eq!(check_nn_args.len(), 2);
    for (idx, &arg) in check_nn_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::NotNull),
            "short-circuit checkNotNull[{idx}] should be NotNull"
        );
    }

    let null_args = marked_arg_exprs(&bwsm.body, "useAlwaysNull");
    assert_eq!(null_args.len(), 3);
    for (idx, &arg) in null_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::AlwaysNull),
            "useAlwaysNull[{idx}] should be AlwaysNull"
        );
    }

    let pick_nn = marked_arg_exprs(&bwsm.body, "pickNotNull")[0];
    let pick_null = marked_arg_exprs(&bwsm.body, "pickAlwaysNull")[0];
    assert_eq!(res.at_use(pick_nn), Some(FlowNullability::NotNull));
    assert_eq!(res.at_use(pick_null), Some(FlowNullability::AlwaysNull));
}

#[test]
fn java_early_exits_instanceof_patterns_and_expression_sources() {
    let src = r#"
class C {
    interface R { void run(); }
    void work() {}
    void useNotNull(Object o) {}
    void useAlwaysNull(Object o) {}
    void useMayBeNull(Object o) {}

    void earlyReturn(String x) { if (x == null) { return; } useNotNull(x); }
    void earlyThrow(String x) { if (x == null) { throw new RuntimeException(); } useNotNull(x); }

    void loopBreakAndContinue(boolean cond, String a, String b) {
        while (cond) { if (a == null) { break; } useNotNull(a); }
        useMayBeNull(a);
        while (cond) { if (b == null) { continue; } useNotNull(b); }
    }

    void patternAndExprSources(Object obj, String param) {
        if (obj instanceof String s) { useNotNull(obj); useNotNull(s); }

        Object fresh = new Object();
        int[] arrNew = new int[2];
        int[] arrInit = { 1, 2 };
        Object selfRef = this;
        Class<?> clsLit = String.class;
        String lit = "!";
        R lam = () -> {};
        R anon = new R() { public void run() {} };
        R mref = this::work;
        int prim = 1; prim += 2; prim++;

        useNotNull(fresh); useNotNull(arrNew); useNotNull(arrInit);
        useNotNull(selfRef); useNotNull(clsLit); useNotNull(lit);
        useNotNull(lam); useNotNull(anon); useNotNull(mref); useNotNull(prim);

        String srcNull = null; String copyNull = srcNull; useAlwaysNull(copyNull);
        String srcOk = "ok"; String copyOk = srcOk; useNotNull(copyOk);

        if (!(obj instanceof String)) { return; }
        useNotNull(obj);
    }
}
"#;
    let (db, sf) = TestDb::single_java(src);

    for name in [".earlyReturn", ".earlyThrow"] {
        let func = find_java_func(&db, sf, name);
        let bwsm = function_body(db.db(), func);
        let res = nullability_flow(db.db(), func);
        let arg = marked_arg_exprs(&bwsm.body, "useNotNull")[0];
        assert_eq!(res.at_use(arg), Some(FlowNullability::NotNull), "{name}");
    }

    let loop_func = find_java_func(&db, sf, ".loopBreakAndContinue");
    let loop_bwsm = function_body(db.db(), loop_func);
    let loop_res = nullability_flow(db.db(), loop_func);
    for arg in marked_arg_exprs(&loop_bwsm.body, "useNotNull") {
        assert_eq!(loop_res.at_use(arg), Some(FlowNullability::NotNull));
    }
    let after_break = marked_arg_exprs(&loop_bwsm.body, "useMayBeNull")[0];
    assert!(loop_res.can_be_null_at(after_break));

    let src_func = find_java_func(&db, sf, ".patternAndExprSources");
    let src_bwsm = function_body(db.db(), src_func);
    let src_res = nullability_flow(db.db(), src_func);
    let nn_args = marked_arg_exprs(&src_bwsm.body, "useNotNull");
    assert_eq!(nn_args.len(), 14, "expected 14 useNotNull sites");
    for (idx, &arg) in nn_args.iter().enumerate() {
        assert_eq!(
            src_res.at_use(arg),
            Some(FlowNullability::NotNull),
            "patternAndExprSources useNotNull[{idx}] should be NotNull"
        );
    }
    let copy_null_arg = marked_arg_exprs(&src_bwsm.body, "useAlwaysNull")[0];
    assert_eq!(
        src_res.at_use(copy_null_arg),
        Some(FlowNullability::AlwaysNull)
    );
    assert_eq!(
        src_res.use_bindings.get(&copy_null_arg),
        Some(&binding_by_name(&src_bwsm.body, "copyNull"))
    );
}

#[test]
fn java_reassignment_transitions_try_catch_finally_switch_and_loops() {
    let mut db = TestDb::new();
    db.add_java(
        r"
package java.util;
public class Objects {
    public static <T> T requireNonNull(T obj) {
        if (obj == null) throw new RuntimeException();
        return obj;
    }
}
",
    );
    let (sf, _) = db.add_java(
        r#"
import java.util.Objects;
class C {
    void mayThrow() throws Exception {}
    String unknownStr() { return null; }
    void useNotNull(Object o) {}
    void useAlwaysNull(Object o) {}
    void useMayBeNull(Object o) {}

    void transitions(boolean cond, int tag, String param, String other) {
        String v = null; useAlwaysNull(v);
        v = unknownStr(); useMayBeNull(v);
        v = "assigned"; useNotNull(v);
        v = null; useAlwaysNull(v);
        v = param; useMayBeNull(v);

        String independentA = "ok";
        String independentB = other;
        if (independentB != null) {
            independentA = null;
            useAlwaysNull(independentA);
            useNotNull(independentB);
        }

        String bothNonNull = null;
        try { mayThrow(); bothNonNull = "tryOk"; }
        catch (Exception e) { useNotNull(e); bothNonNull = "catchOk"; }
        useNotNull(bothNonNull);

        String onlyTryNonNull = null;
        try { mayThrow(); onlyTryNonNull = "tryOk"; }
        catch (Exception e) {}
        useMayBeNull(onlyTryNonNull);

        String finallySetsNonNull = null;
        try { mayThrow(); } catch (Exception e) {}
        finally { finallySetsNonNull = "alwaysSet"; }
        useNotNull(finallySetsNonNull);

        String loopDirty = "init";
        String loopClean = "init";
        do {
            useMayBeNull(loopDirty);
            useNotNull(loopClean);
            loopDirty = null;
        } while (cond);

        String forDirty = "init";
        for (int i = 0; i < 3; i++) {
            useMayBeNull(forDirty);
            if (i == 1) { forDirty = null; }
        }

        String swAllNonNull = null;
        switch (tag) {
            case 1: swAllNonNull = "one"; break;
            default: swAllNonNull = "other"; break;
        }
        useNotNull(swAllNonNull);

        String swMixed = null;
        switch (param) {
            case null -> swMixed = null;
            default -> swMixed = "nonNull";
        }
        useMayBeNull(swMixed);

        Objects.requireNonNull(other);
        useMayBeNull(other);
    }
}
"#,
    );
    db.seal_workspace();

    let func = find_java_func(&db, sf, ".transitions");
    let bwsm = function_body(db.db(), func);
    let res = nullability_flow(db.db(), func);

    let nn_args = marked_arg_exprs(&bwsm.body, "useNotNull");
    assert_eq!(nn_args.len(), 7, "expected 7 useNotNull sites");
    for (idx, &arg) in nn_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::NotNull),
            "transitions useNotNull[{idx}] should be NotNull"
        );
    }

    let null_args = marked_arg_exprs(&bwsm.body, "useAlwaysNull");
    assert_eq!(null_args.len(), 3, "expected 3 useAlwaysNull sites");
    for (idx, &arg) in null_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::AlwaysNull),
            "transitions useAlwaysNull[{idx}] should be AlwaysNull"
        );
    }

    let maybe_args = marked_arg_exprs(&bwsm.body, "useMayBeNull");
    assert_eq!(maybe_args.len(), 7, "expected 7 useMayBeNull sites");
    for (idx, &arg) in maybe_args.iter().enumerate() {
        assert!(
            res.can_be_null_at(arg),
            "transitions useMayBeNull[{idx}] should allow null, got {:?}",
            res.at_use(arg)
        );
    }
}

#[test]
fn kotlin_ref_equality_elvis_exits_type_checks_and_when_narrowings() {
    let src = r#"
fun useNotNull(x: Any?) {}
fun useAlwaysNull(x: Any?) {}
fun useMayBeNull(x: Any?) {}

fun <T> genericCheck(x: Any?) {
    if (x is T) { useMayBeNull(x) }
}

fun check(a: String?, b: String?, c: String?, anyVal: Any?) {
    if (a !== null) { useNotNull(a) } else { useAlwaysNull(a) }
    if (null === b) { useAlwaysNull(b) } else { useNotNull(b) }
    if (a != null && b != null) { useNotNull(a); useNotNull(b) }
    if (!(c == null)) { useNotNull(c) } else { useAlwaysNull(c) }
    if (anyVal is String?) { useMayBeNull(anyVal) }

    when (a) {
        null -> useMayBeNull(a)
        else -> useNotNull(a)
    }
    when {
        b == null -> useAlwaysNull(b)
        else -> useNotNull(b)
    }

    val kcls = String::class
    useNotNull(kcls)

    var asserted: String? = c
    val len = asserted!!.length
    useNotNull(asserted)

    val nonNullAfterThrow = c ?: throw RuntimeException()
    useNotNull(nonNullAfterThrow)
    useNotNull(c)

    val nonNullAfterReturn = a ?: return
    useNotNull(nonNullAfterReturn)
    useNotNull(a)

    val tpl = "hi $a"
    useNotNull(tpl)
}
"#;
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();

    let gen_func = find_kotlin_func(&db, sf, "genericCheck");
    let gen_bwsm = function_body(db.db(), gen_func);
    let gen_res = nullability_flow(db.db(), gen_func);
    let gen_arg = marked_arg_exprs(&gen_bwsm.body, "useMayBeNull")[0];
    assert!(gen_res.can_be_null_at(gen_arg));

    let func = find_kotlin_func(&db, sf, "check");
    let bwsm = function_body(db.db(), func);
    let res = nullability_flow(db.db(), func);

    let nn_args = marked_arg_exprs(&bwsm.body, "useNotNull");
    assert_eq!(nn_args.len(), 14, "expected 14 Kotlin useNotNull sites");
    for (idx, &arg) in nn_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::NotNull),
            "Kotlin useNotNull[{idx}] should be NotNull"
        );
        assert!(!res.can_be_null_at(arg));
    }

    let null_args = marked_arg_exprs(&bwsm.body, "useAlwaysNull");
    assert_eq!(null_args.len(), 4, "expected 4 Kotlin useAlwaysNull sites");
    for (idx, &arg) in null_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::AlwaysNull),
            "Kotlin useAlwaysNull[{idx}] should be AlwaysNull"
        );
    }

    let maybe_args = marked_arg_exprs(&bwsm.body, "useMayBeNull");
    assert_eq!(maybe_args.len(), 2, "expected 2 Kotlin useMayBeNull sites");
    for (idx, &arg) in maybe_args.iter().enumerate() {
        assert!(
            res.can_be_null_at(arg),
            "Kotlin useMayBeNull[{idx}] should allow null"
        );
    }
}

#[test]
fn kotlin_contracts_in_place_lambdas_nonlocal_exits_and_nested_captures() {
    let mut db = TestDb::new();
    db.add_kotlin(
        r"
package kotlin.contracts
enum class InvocationKind { AT_MOST_ONCE, AT_LEAST_ONCE, EXACTLY_ONCE, UNKNOWN }
interface Effect
interface SimpleEffect : Effect { infix fun implies(booleanExpression: Boolean): Effect }
interface ContractBuilder {
    fun returns(): SimpleEffect
    fun <R> callsInPlace(lambda: () -> R, kind: InvocationKind = InvocationKind.UNKNOWN): Effect
}
fun contract(builder: ContractBuilder.() -> Unit) {}
",
    );
    let (sf, _) = db.add_kotlin(
        r#"
import kotlin.contracts.*
fun useNotNull(x: Any?) {}
fun useMayBeNull(x: Any?) {}
fun invokeLater(block: () -> Unit) {}

fun <T : Any> checkNotNullHelper(value: T?): T {
    contract { returns() implies (value != null) }
    if (value == null) throw RuntimeException()
    return value
}
fun <T : Any> requireNotNullHelper(value: T?): T {
    contract { returns() implies (value != null) }
    if (value == null) throw RuntimeException()
    return value
}
inline fun <R> runOnce(block: () -> R): R {
    contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }
    return block()
}

fun checkContractsAndLambdas(cond: Boolean, a: String?, b: String?) {
    checkNotNullHelper(a)
    useNotNull(a)

    requireNotNullHelper(b)
    useNotNull(b)

    var mutableInPlace: String? = null
    runOnce {
        mutableInPlace = "initialized"
        useNotNull(mutableInPlace)
    }
    useNotNull(mutableInPlace)

    var nestedMutated: String? = "ok"
    invokeLater { invokeLater { nestedMutated = null } }
    useMayBeNull(nestedMutated)

    var nonlocalVar: String? = "ok"
    try {
        if (cond) {
            runOnce {
                nonlocalVar = null
                return
            }
        }
    } finally {
        useMayBeNull(nonlocalVar)
    }
}
"#,
    );
    db.seal_workspace();

    let func = find_kotlin_func(&db, sf, "checkContractsAndLambdas");
    let bwsm = function_body(db.db(), func);
    let res = nullability_flow(db.db(), func);

    let nn_args = marked_arg_exprs(&bwsm.body, "useNotNull");
    assert_eq!(
        nn_args.len(),
        4,
        "expected 4 contract/in-place useNotNull sites"
    );
    for (idx, &arg) in nn_args.iter().enumerate() {
        assert_eq!(
            res.at_use(arg),
            Some(FlowNullability::NotNull),
            "contract/in-place useNotNull[{idx}] should be NotNull"
        );
    }

    let maybe_args = marked_arg_exprs(&bwsm.body, "useMayBeNull");
    assert_eq!(maybe_args.len(), 2, "expected 2 useMayBeNull sites");
    for (idx, &arg) in maybe_args.iter().enumerate() {
        assert!(
            res.can_be_null_at(arg),
            "contract/in-place useMayBeNull[{idx}] should allow null, got {:?}",
            res.at_use(arg)
        );
    }
}

#[test]
fn incremental_guard_toggles_and_kotlin_script_nullability_flow() {
    let java_unguarded = "class C { void use(Object o) {} void f(String s) { use(s); } }";
    let java_guarded =
        "class C { void use(Object o) {} void f(String s) { if (s == null) return; use(s); } }";
    let (mut java_db, java_sf) = TestDb::single_java(java_unguarded);

    let check_java = |db: &TestDb| {
        let func = find_java_func(db, java_sf, ".f");
        let bwsm = function_body(db.db(), func);
        let res = nullability_flow(db.db(), func);
        let arg = marked_arg_exprs(&bwsm.body, "use")[0];
        res.at_use(arg)
    };
    assert!(check_java(&java_db).is_some_and(FlowNullability::can_be_null));
    java_db.set_file_text(java_sf, java_guarded);
    assert_eq!(check_java(&java_db), Some(FlowNullability::NotNull));
    java_db.set_file_text(java_sf, java_unguarded);
    assert!(check_java(&java_db).is_some_and(FlowNullability::can_be_null));

    let kt_unguarded = "fun use(x: Any?) {}\nfun scriptFn(s: String?) { use(s) }";
    let kt_guarded =
        "fun use(x: Any?) {}\nfun scriptFn(s: String?) { val checked = s ?: return; use(s) }";
    let mut kt_db = TestDb::new();
    let (kt_sf, _) = kt_db.add_file_lang(kt_unguarded, Language::KotlinScript);
    kt_db.seal_workspace();

    let check_kt = |db: &TestDb| {
        let func = find_kotlin_func(db, kt_sf, "scriptFn");
        let bwsm = function_body(db.db(), func);
        let res = nullability_flow(db.db(), func);
        let arg = marked_arg_exprs(&bwsm.body, "use")[0];
        res.at_use(arg)
    };
    assert_eq!(check_kt(&kt_db), Some(FlowNullability::Nullable));
    kt_db.set_file_text(kt_sf, kt_guarded);
    assert_eq!(check_kt(&kt_db), Some(FlowNullability::NotNull));
    kt_db.set_file_text(kt_sf, kt_unguarded);
    assert_eq!(check_kt(&kt_db), Some(FlowNullability::Nullable));
}

#[test]
fn kotlin_elvis_with_null_fallback_and_nullable_typealias_type_check_stay_sound() {
    let src = r#"
typealias MaybeStr = String?
fun use(x: Any?) {}

fun elvisCases(maybe: String?, other: String?) {
    val fromMaybe = maybe ?: null
    use(fromMaybe)

    val definitely = "hello"
    val fromNonNull = definitely ?: null
    use(fromNonNull)

    val alwaysNull: String? = null
    val fromNull = alwaysNull ?: null
    use(fromNull)

    val nested = (maybe ?: other) ?: null
    use(nested)
}

fun aliasCheck(x: Any?) {
    if (x is MaybeStr) {
        use(x)
    }
}
"#;
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();

    let elvis_fn = find_kotlin_func(&db, sf, "elvisCases");
    let elvis_bwsm = function_body(db.db(), elvis_fn);
    let elvis_res = nullability_flow(db.db(), elvis_fn);
    let args = marked_arg_exprs(&elvis_bwsm.body, "use");
    assert_eq!(args.len(), 4);
    assert_eq!(elvis_res.at_use(args[0]), Some(FlowNullability::Nullable));
    assert_eq!(elvis_res.at_use(args[1]), Some(FlowNullability::NotNull));
    assert_eq!(elvis_res.at_use(args[2]), Some(FlowNullability::AlwaysNull));
    assert_eq!(elvis_res.at_use(args[3]), Some(FlowNullability::Nullable));

    let alias_fn = find_kotlin_func(&db, sf, "aliasCheck");
    let alias_bwsm = function_body(db.db(), alias_fn);
    let alias_res = nullability_flow(db.db(), alias_fn);
    let alias_arg = marked_arg_exprs(&alias_bwsm.body, "use")[0];
    assert!(
        alias_res.can_be_null_at(alias_arg),
        "nullable typealias `is MaybeStr` must not narrow to NotNull, got {:?}",
        alias_res.at_use(alias_arg)
    );
}

#[test]
fn kotlin_side_effecting_elvis_and_branch_values_follow_cfg_edges() {
    let src = r#"
fun use(x: Any?) {}

fun alwaysNullFallbackMutates(flag: Boolean) {
    var x: String? = null
    val result = x ?: if (flag) { x = "a"; null } else { x = "b"; null }
    use(result); use(x)
}

fun nullableFallbackMutates(flag: Boolean, param: String?) {
    var x: String? = param
    val result = x ?: if (flag) { x = "a"; null } else { x = "b"; null }
    use(result); use(x)
}

fun fallbackMutatesAndReturnsLocal(flag: Boolean) {
    var x: String? = null
    val result = x ?: if (flag) { x = "a"; x } else { "b" }
    use(result); use(x)
}

fun nestedSideEffectingElvis(flag: Boolean, paramX: String?, paramY: String?) {
    var x1: String? = null; var y1: String? = null
    val r1 = x1 ?: (y1 ?: if (flag) { x1 = "a"; y1 = "b"; null } else { x1 = "c"; y1 = "d"; null })
    use(r1); use(x1); use(y1)

    var x2: String? = paramX; var y2: String? = paramY
    val r2 = x2 ?: (y2 ?: if (flag) { x2 = "a"; y2 = "b"; null } else { x2 = "c"; y2 = "d"; null })
    use(r2)
}

fun leftNestedSideEffectingElvis(flag: Boolean, param: String?) {
    var x1: String? = null; val y1: String? = null
    val r1 = (x1 ?: if (flag) { x1 = "a"; null } else { x1 = "b"; null }) ?: y1
    use(r1); use(x1)

    var x2: String? = null; val y2: String = "ok"
    val r2 = (x2 ?: if (flag) { x2 = "a"; null } else { x2 = "b"; null }) ?: y2
    use(r2); use(x2)

    var x3: String? = param; val y3: String? = null
    val r3 = (x3 ?: if (flag) { x3 = "a"; null } else { x3 = "b"; null }) ?: y3
    use(r3); use(x3)
}

fun siblingIfAndElvisReturn(flag: Boolean, param: String?) {
    var x: String? = param
    val ifRes = if (flag) { x = "a"; null } else { "b" }
    use(ifRes)

    val retRes = param ?: return
    use(retRes); use(param)
}
"#;
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();

    let check = |name: &str, expected: &[FlowNullability]| {
        let func = find_kotlin_func(&db, sf, name);
        let bwsm = function_body(db.db(), func);
        let res = nullability_flow(db.db(), func);
        let args = marked_arg_exprs(&bwsm.body, "use");
        assert_eq!(args.len(), expected.len(), "{name}: site count");
        for (idx, (&arg, &exp)) in args.iter().zip(expected).enumerate() {
            assert_eq!(res.at_use(arg), Some(exp), "{name}[{idx}]");
        }
    };

    use FlowNullability::{AlwaysNull, NotNull, Nullable};
    check("alwaysNullFallbackMutates", &[AlwaysNull, NotNull]);
    check("nullableFallbackMutates", &[Nullable, NotNull]);
    check("fallbackMutatesAndReturnsLocal", &[NotNull, Nullable]);
    check(
        "nestedSideEffectingElvis",
        &[AlwaysNull, NotNull, NotNull, Nullable],
    );
    check(
        "leftNestedSideEffectingElvis",
        &[AlwaysNull, NotNull, NotNull, NotNull, Nullable, NotNull],
    );
    check("siblingIfAndElvisReturn", &[Nullable, NotNull, NotNull]);
}
