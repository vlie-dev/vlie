// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exhaustive public-API contract tests for Kotlin flow diagnostics
//! (`vlie_cfg_queries::flow_diagnostics` and `file_flow_diagnostics`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_cfg_queries::{file_flow_diagnostics, flow_diagnostics};
use vlie_core::{KotlinCompilerVersion, KotlinVersion, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::file_functions;
use vlie_salsa::{
    Compilation, CompilationId, DiagnosticsConfig, FileCompilations, KotlincOptions,
    LanguageVersions, TestDb,
};

fn file_diags(source: &str) -> Vec<Diagnostic> {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    file_flow_diagnostics(db.db(), file).to_vec()
}

fn file_diags_all_checks(source: &str) -> Vec<Diagnostic> {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let cfg = DiagnosticsConfig::builder(
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .new(db.db());
    cfg.enable_all(db.db_mut());
    db.db_mut().set_diagnostics_config(cfg);
    file_flow_diagnostics(db.db(), file).to_vec()
}

fn file_diags_with_versions(source: &str, versions: TargetVersions) -> Vec<Diagnostic> {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let lv = LanguageVersions::new(db.db(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(lv);
    file_flow_diagnostics(db.db(), file).to_vec()
}

fn file_diags_with_wextra(source: &str) -> Vec<Diagnostic> {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let file_id = file.file_id(db.db());
    let comp = CompilationId {
        module: "m".into(),
        name: "main".into(),
    };
    let opts = Compilation {
        kotlinc: Some(Arc::new(KotlincOptions::parse(&["-Wextra".to_string()]))),
        ..Default::default()
    };
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(file_id, comp.clone())]),
        BTreeMap::from([(comp, opts)]),
    );
    db.db_mut().set_file_compilations(table);
    file_flow_diagnostics(db.db(), file).to_vec()
}

fn matching(diags: &[Diagnostic], kind: DiagnosticKind) -> Vec<&Diagnostic> {
    diags.iter().filter(|d| d.kind == kind).collect()
}

fn args_of(diags: &[Diagnostic], kind: DiagnosticKind) -> Vec<Vec<&str>> {
    matching(diags, kind)
        .into_iter()
        .map(|d| d.args.iter().map(SmolStr::as_str).collect())
        .collect()
}

fn names_of(diags: &[Diagnostic], kind: DiagnosticKind) -> Vec<&str> {
    matching(diags, kind)
        .into_iter()
        .map(|d| d.args[0].as_str())
        .collect()
}

fn snippet<'a>(source: &'a str, diag: &Diagnostic) -> &'a str {
    let start: usize = diag.range.start().into();
    let end: usize = diag.range.end().into();
    source[start..end].trim()
}

// ── Definite assignment (K21001) ───────────────────────────────────────────

#[test]
fn uninitialized_val_and_var_reads_report_binding_names_and_spans() {
    let source = "fun f(): Int { val a: Int; var b: Int; return a + b }\n";
    let diags = file_diags(source);
    let hits = matching(&diags, DiagnosticKind::KUninitializedVariable);
    assert_eq!(
        names_of(&diags, DiagnosticKind::KUninitializedVariable),
        ["a", "b"]
    );
    assert_eq!(snippet(source, hits[0]), "a");
    assert_eq!(snippet(source, hits[1]), "b");
}

#[test]
fn if_else_definite_assignment_across_both_vs_single_branch() {
    let source = r#"
fun both(c: Boolean): Int { val x: Int; if (c) { x = 1 } else { x = 2 }; return x }
fun onlyThen(c: Boolean): Int { val y: Int; if (c) { y = 1 } else { val o = 0 }; return y }
fun onlyElse(c: Boolean): Int { val z: Int; if (c) { val o = 0 } else { z = 2 }; return z }
fun noElse(c: Boolean): Int { var w: Int; if (c) { w = 3 }; return w }
"#;
    assert_eq!(
        names_of(&file_diags(source), DiagnosticKind::KUninitializedVariable),
        ["y", "z", "w"]
    );
}

#[test]
fn when_definite_assignment_exhaustive_vs_non_exhaustive() {
    let source = r#"
enum class Color { RED, GREEN }
sealed class Shape { class Circle : Shape(); class Square : Shape() }
fun exBool(b: Boolean): Int { val x: Int; when (b) { true -> x = 1; false -> x = 2 }; return x }
fun exEnum(c: Color): Int { val x: Int; when (c) { Color.RED -> x = 1; Color.GREEN -> x = 2 }; return x }
fun exSealed(s: Shape): Int { val x: Int; when (s) { is Shape.Circle -> x = 1; is Shape.Square -> x = 2 }; return x }
fun exElse(n: Int): Int { val x: Int; when (n) { 1 -> x = 10; else -> x = 20 }; return x }
fun nonExInt(n: Int): Int { val missInt: Int; when (n) { 1 -> missInt = 10 }; return missInt }
fun skipBranch(b: Boolean): Int { val missBranch: Int; when (b) { true -> missBranch = 1; false -> {} }; return missBranch }
"#;
    let diags = file_diags(source);
    assert_eq!(
        names_of(&diags, DiagnosticKind::KUninitializedVariable),
        ["missInt", "missBranch"]
    );
    assert!(matching(&diags, DiagnosticKind::KNoElseInWhen).is_empty());
}

#[test]
fn try_catch_and_finally_definite_assignment() {
    let source = r#"
class Boom : Throwable()
fun risky() {}
fun both(): Int { var x: Int; try { risky(); x = 1 } catch (e: Boom) { x = 2 }; return x }
fun onlyTry(): Int { var inTry: Int; try { risky(); inTry = 1 } catch (e: Boom) {}; return inTry }
fun onlyCatch(): Int { var inCatch: Int; try { risky() } catch (e: Boom) { inCatch = 2 }; return inCatch }
fun inFinally(): Int { var fin: Int; try { risky() } catch (e: Boom) {} finally { fin = 3 }; return fin }
"#;
    assert_eq!(
        names_of(&file_diags(source), DiagnosticKind::KUninitializedVariable),
        ["inTry", "inCatch"]
    );
}

#[test]
fn loop_definite_assignment_do_while_vs_while_and_for() {
    let source = r#"
fun doWhile(c: Boolean): Int { var x: Int; do { x = 1 } while (c); return x }
fun whileTrueBreak(): Int { var x: Int; while (true) { x = 1; break }; return x }
fun whileLoop(c: Boolean): Int { var fromWhile: Int; while (c) { fromWhile = 1 }; return fromWhile }
fun forLoop(items: List<Int>): Int { var fromFor: Int; for (i in items) { fromFor = i }; return fromFor }
"#;
    assert_eq!(
        names_of(&file_diags(source), DiagnosticKind::KUninitializedVariable),
        ["fromWhile", "fromFor"]
    );
}

#[test]
fn lateinit_local_and_property_allow_read_and_reassignment() {
    let source = r#"
fun localLateinit(): String { lateinit var s: String; val a = s; s = "one"; s = "two"; return a }
class Holder { lateinit var prop: String; init { val o = prop; prop = o } }
"#;
    let diags = file_diags(source);
    assert!(matching(&diags, DiagnosticKind::KUninitializedVariable).is_empty());
    assert!(matching(&diags, DiagnosticKind::KValReassignment).is_empty());
}

#[test]
fn short_circuit_elvis_and_nothing_prune_unassigned_paths() {
    let source = r#"
import kotlin.contracts.InvocationKind
import kotlin.contracts.contract

class Boom : Throwable()
fun fail(): Nothing = throw Boom()
inline fun runOnce(block: () -> Unit): Boolean {
    contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }; block(); return true
}
inline fun runOnceInt(block: () -> Int): Int {
    contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }; return block()
}

fun nothingPrunes(c: Boolean): Int {
    val a: Int; if (c) { a = 1 } else { fail() }
    val b: Int; if (c) { b = 2 } else { throw Boom() }
    val d: Int; if (c) { d = 3 } else { return 0 }
    return a + b + d
}
fun elvisPrunes(c: Boolean, opt: Int?): Int {
    val x: Int; if (c) { x = 1 } else { val v = opt ?: return 0; x = v }
    val y: Int; if (c) { y = 2 } else { val v = opt ?: fail(); y = v }
    return x + y
}
fun elvisMaySkipRhs(opt: Int?): Int {
    val missedElvis: Int
    val v = opt ?: runOnceInt { missedElvis = 1; 0 }
    return missedElvis + v
}
fun shortCircuitAndOr(c: Boolean): Int {
    val andVar: Int
    if (c && runOnce { andVar = 1 }) { val ok = andVar } else { val bad = andVar }
    val orVar: Int
    if (c || !runOnce { orVar = 2 }) { val bad = orVar } else { val ok = orVar }
    return 0
}
"#;
    assert_eq!(
        names_of(&file_diags(source), DiagnosticKind::KUninitializedVariable),
        ["missedElvis", "andVar", "orVar"]
    );
}

#[test]
fn param_defaults_reject_self_and_later_reads_including_in_lambdas() {
    let source = r#"
fun validDefault(a: Int = 1, b: Int = a) {}
fun selfDefault(a: Int = a) {}
fun forwardDefault(a: Int = b, b: Int = 1) {}
fun lambdaForwardDefault(a: Int = { c }(), c: Int = 1) {}
class CtorDefaults(a: Int = d, d: Int = 1)
"#;
    assert_eq!(
        names_of(&file_diags(source), DiagnosticKind::KUninitializedVariable),
        ["a", "b", "c", "d"]
    );
}

#[test]
fn called_local_is_read_respects_compiler_version_and_allows_local_fun_recursion() {
    let source = r#"
fun callUnassigned() { val g: () -> Unit; g() }
fun recursiveLocal(n: Int): Int {
    fun rec(k: Int): Int { return if (k <= 0) 0 else rec(k - 1) }
    return rec(n)
}
"#;
    assert_eq!(
        names_of(&file_diags(source), DiagnosticKind::KUninitializedVariable),
        ["g"]
    );

    let older = TargetVersions {
        kotlin: KotlinVersion::V2_1,
        kotlin_compiler: Some(KotlinCompilerVersion::new(2, 1, 20)),
        ..TargetVersions::default()
    };
    assert!(
        matching(
            &file_diags_with_versions(source, older),
            DiagnosticKind::KUninitializedVariable
        )
        .is_empty()
    );

    let v220 = TargetVersions {
        kotlin: KotlinVersion::V2_1,
        kotlin_compiler: Some(KotlinCompilerVersion::new(2, 2, 0)),
        ..TargetVersions::default()
    };
    assert_eq!(
        names_of(
            &file_diags_with_versions(source, v220),
            DiagnosticKind::KUninitializedVariable
        ),
        ["g"]
    );
}

#[test]
fn lambda_checks_outer_unassigned_local_but_defers_class_property_reads() {
    let source = r#"
fun outerLocal(): Int { val x: Int; val reader = { x }; x = 1; return reader() }
class DeferredProperty { val reader = { later }; val later: Int = 42 }
"#;
    assert_eq!(
        names_of(&file_diags(source), DiagnosticKind::KUninitializedVariable),
        ["x"]
    );
}

// ── Val reassignment (K21002) ──────────────────────────────────────────────

#[test]
fn val_reassignment_direct_deferred_parameter_and_var_contrast() {
    let source = r#"
fun direct(p: Int) {
    val a = 1; a = 2
    val b: Int; b = 1; b = 2
    p = 3
    var mutable = 1; mutable = 2; mutable = 3
}
"#;
    assert_eq!(
        names_of(&file_diags(source), DiagnosticKind::KValReassignment),
        ["a", "b", "p"]
    );
}

#[test]
fn val_reassignment_in_loops_and_after_conditional_branches() {
    let source = r#"
fun inLoops(c: Boolean, items: List<Int>) {
    val inWhile: Int; while (c) { inWhile = 1 }
    val inFor: Int; for (i in items) { inFor = i }
    val inDoWhile: Int; do { inDoWhile = 1 } while (c)
}
fun afterConditional(c: Boolean) {
    val splitOk: Int; if (c) { splitOk = 1 } else { splitOk = 2 }
    val overwritten: Int; if (c) { overwritten = 1 }; overwritten = 2
}
"#;
    let diags = file_diags(source);
    let mut actual = names_of(&diags, DiagnosticKind::KValReassignment);
    actual.sort();
    assert_eq!(actual, ["inDoWhile", "inFor", "inWhile", "overwritten"]);
}

#[test]
fn val_reassignment_across_try_catch_and_finally() {
    let source = r#"
class Boom : Throwable()
fun risky() {}
fun inTryAndCatch() { val tc: Int; try { tc = 1; risky() } catch (e: Boom) { tc = 2 } }
fun inTryAndFinally() { val tf: Int; try { risky(); tf = 1 } finally { tf = 2 } }
"#;
    assert_eq!(
        names_of(&file_diags(source), DiagnosticKind::KValReassignment),
        ["tc", "tf"]
    );
}

#[test]
fn calls_in_place_contracts_govern_val_initialization_and_reassignment() {
    let source = r#"
import kotlin.contracts.InvocationKind
import kotlin.contracts.contract

inline fun runOnce(block: () -> Unit) {
    contract { callsInPlace(block, InvocationKind.EXACTLY_ONCE) }; block()
}
inline fun runAtLeastOnce(block: () -> Unit) {
    contract { callsInPlace(block, InvocationKind.AT_LEAST_ONCE) }; block()
}
inline fun runAtMostOnce(block: () -> Unit) {
    contract { callsInPlace(block, InvocationKind.AT_MOST_ONCE) }; block()
}
inline fun runUnknown(block: () -> Unit) {
    contract { callsInPlace(block, InvocationKind.UNKNOWN) }; block()
}

fun exactlyOnce(): Int {
    val ok: Int; runOnce { ok = 1 }
    val again: Int; runOnce { again = 1 }; again = 2
    val pre = 1; runOnce { pre = 2 }
    return ok + again + pre
}
fun atLeastOnce(): Int {
    var v: Int; runAtLeastOnce { v = 1 }
    val badVal: Int; runAtLeastOnce { badVal = 1 }
    return v + badVal
}
fun atMostOnce(): Int {
    val maybe: Int; runAtMostOnce { maybe = 1 }; val r = maybe
    val afterMost: Int; runAtMostOnce { afterMost = 1 }; afterMost = 2
    return r + afterMost
}
fun unknown(): Int { val unk: Int; runUnknown { unk = 1 }; return unk }
"#;
    let diags = file_diags(source);
    assert_eq!(
        names_of(&diags, DiagnosticKind::KValReassignment),
        ["again", "pre", "badVal", "afterMost", "unk"]
    );
    assert_eq!(
        names_of(&diags, DiagnosticKind::KUninitializedVariable),
        ["maybe", "unk"]
    );
}

#[test]
fn captured_val_and_param_reassignment_in_non_inline_lambda_and_local_fun() {
    let source = r#"
fun nonInline(block: () -> Unit) = block()
fun capturedWrites(param: Int) {
    val initialized = 1; var mutable = 1
    nonInline { initialized = 2; param = 3; mutable = 4 }
    fun local() { initialized = 5; param = 6; mutable = 7 }
    local()
}
"#;
    assert_eq!(
        names_of(&file_diags(source), DiagnosticKind::KValReassignment),
        ["initialized", "param", "initialized", "param"]
    );
}

#[test]
fn compound_assignment_distinguishes_plus_from_plus_assign_on_val() {
    let source = r#"
class ImmutableAcc { operator fun plus(n: Int): ImmutableAcc = this }
class MutableAcc { operator fun plusAssign(n: Int) {} }
fun testCompound() {
    val imm = ImmutableAcc(); imm += 1
    val mut = MutableAcc(); mut += 1
}
"#;
    assert_eq!(
        names_of(&file_diags(source), DiagnosticKind::KValReassignment),
        ["imm"]
    );
}

// ── Class initialization (ClassInit) ───────────────────────────────────────

#[test]
fn class_init_properties_init_blocks_and_primary_constructor_params() {
    let source = r#"
class GoodInit(val ctorVal: Int, raw: Int) {
    val deferred: Int
    init { deferred = ctorVal + raw }
    val derived: Int = deferred + ctorVal
}
class BadInit(val ctorProp: Int, cond: Boolean) {
    val forward: Int = later
    val later: Int = 1
    init { val earlyRead = afterInit; ctorProp = 9 }
    val afterInit: Int = 2
    val assignedTwice: Int = 1
    init { assignedTwice = 2 }
    val twoInits: Int
    init { twoInits = 1 }
    init { twoInits = 2 }
    val partial: Int
    init { if (cond) { partial = 1 }; val readPartial = partial }
}
"#;
    let diags = file_diags(source);
    assert_eq!(
        names_of(&diags, DiagnosticKind::KUninitializedVariable),
        ["later", "afterInit", "partial"]
    );
    assert_eq!(
        names_of(&diags, DiagnosticKind::KValReassignment),
        ["ctorProp", "assignedTwice", "twoInits"]
    );
}

#[test]
fn class_init_skips_super_constructor_arg_and_outer_local_shadowing() {
    let source = r#"
open class Base(x: Int)
class Sub : Base(prop) { val prop: Int = 1 }
fun outerScope() {
    val shadowed = 10
    class Local { init { val v = shadowed }; val shadowed: Int = 20 }
}
"#;
    assert!(matching(&file_diags(source), DiagnosticKind::KUninitializedVariable).is_empty());
}

// ── Missing return (K20001) ────────────────────────────────────────────────

#[test]
fn missing_return_across_branches_when_try_and_nothing() {
    let source = r#"
class Boom : Throwable()
fun fail(): Nothing = throw Boom()
fun emptyInt(): Int {}
fun oneBranch(c: Boolean): Int { if (c) { return 1 } }
fun bothBranches(c: Boolean): Int { if (c) { return 1 } else { return 2 } }
fun allWhen(b: Boolean): Int { when (b) { true -> return 1; false -> return 2 } }
fun tryAndCatch(): Int { try { return 1 } catch (e: Boom) { return 2 } }
fun tryOnly(): Int { try { return 1 } catch (e: Boom) {} }
fun endsThrow(): Int { throw Boom() }
fun endsNothing(): Int { fail() }
"#;
    let diags = file_diags(source);
    let hits = matching(&diags, DiagnosticKind::KNoReturnInFunctionWithBlockBody);
    assert_eq!(
        args_of(&diags, DiagnosticKind::KNoReturnInFunctionWithBlockBody),
        vec![
            vec!["emptyInt", "Int"],
            vec!["oneBranch", "Int"],
            vec!["tryOnly", "Int"],
        ]
    );
    for hit in hits {
        assert_eq!(snippet(source, hit), "}");
    }
}

#[test]
fn missing_return_respects_unit_nothing_typealiases_expression_body_and_written_types() {
    let source = r#"
typealias MyUnit = Unit
typealias MyInt = Int
fun implicitUnit() {}
fun explicitUnit(): Unit {}
fun explicitNothing(): Nothing {}
fun aliasedUnit(): MyUnit {}
fun exprBody(): Int = 1
fun nullableUnit(): Unit? {}
fun aliasedInt(): MyInt {}
fun funcReturn(): (Int) -> String {}
fun <T> dnnReturn(): T & Any {}
"#;
    assert_eq!(
        args_of(
            &file_diags(source),
            DiagnosticKind::KNoReturnInFunctionWithBlockBody
        ),
        vec![
            vec!["nullableUnit", "Unit"],
            vec!["aliasedInt", "MyInt"],
            vec!["funcReturn", "(Int) -> String"],
            vec!["dnnReturn", "T & Any"],
        ]
    );
}

#[test]
fn missing_return_in_getters_local_functions_and_anonymous_functions() {
    let source = r#"
fun consume(fn: () -> Any) {}
val badGetter: Int get() {}
val goodGetter: Int get() { return 1 }
fun host(c: Boolean) {
    fun badLocal(): Int {}
    val namedAnon = fun(): Int {}
    consume(fun(): String {})
    try { if (c) return } finally { consume(fun(): Int {}) }
}
"#;
    assert_eq!(
        args_of(
            &file_diags(source),
            DiagnosticKind::KNoReturnInFunctionWithBlockBody
        ),
        vec![
            vec!["badGetter", "Int"],
            vec!["badLocal", "Int"],
            vec!["namedAnon", "Int"],
            vec!["<anonymous>", "String"],
            vec!["<anonymous>", "Int"],
        ]
    );
}

// ── Non-exhaustive when (K22006) ───────────────────────────────────────────

#[test]
fn non_exhaustive_when_on_finite_subjects_expressions_and_lambda_tails() {
    let source = r#"
enum class Mode { FAST, SLOW }
sealed class Node { class Leaf : Node(); class Branch : Node() }
fun missingCases(b: Boolean, m: Mode, s: Node, n: Int) {
    when (b) { true -> {} }
    when (m) { Mode.FAST -> {} }
    when (s) { is Node.Leaf -> {} }
    val exprInt = when (n) { 1 -> 10 }
    when (n) { 1 -> {} }
    val emptyExpr = when (n) {}
    val nonFiniteTail = { k: Int -> when (k) { 1 -> 10 } }
    val finiteTail = { flag: Boolean -> when (flag) { true -> 1 } }
}
"#;
    let diags = file_diags(source);
    let hits = matching(&diags, DiagnosticKind::KNoElseInWhen);
    assert_eq!(hits.len(), 5);
    for hit in hits {
        assert_eq!(snippet(source, hit), "when");
    }
}

// ── Unreachable code (K20003), tailrec in try (K11010), liveness, gates ────

#[test]
fn unreachable_code_off_by_default_and_enabled_by_config_or_wextra() {
    let source = r#"
class Boom : Throwable()
fun fail(): Nothing = throw Boom()
fun afterReturn(): Int { return 1; val dead1 = 2; val dead2 = 3 }
fun afterThrow() { throw Boom(); val dead = 1 }
fun afterBreak(c: Boolean) { while (c) { break; val dead = 1 } }
fun afterContinue(c: Boolean) { while (c) { continue; val dead = 1 } }
fun afterNothing(): Int { val x = fail() + 1; return x }
fun afterBothReturn(c: Boolean): Int { if (c) { return 1 } else { return 2 }; val dead = 3 }
fun insideLambda() { val f = { throw Boom(); val dead = 1 } }
"#;
    assert!(matching(&file_diags(source), DiagnosticKind::KUnreachableCode).is_empty());
    assert_eq!(
        matching(
            &file_diags_all_checks(source),
            DiagnosticKind::KUnreachableCode
        )
        .len(),
        7
    );
    assert_eq!(
        matching(
            &file_diags_with_wextra(source),
            DiagnosticKind::KUnreachableCode
        )
        .len(),
        7
    );
}

#[test]
fn tailrec_in_try_reports_top_level_and_class_methods_and_respects_config() {
    let source = r#"
class Boom : Throwable()
tailrec fun badTop(n: Int): Int {
    if (n <= 0) return 0
    try { return badTop(n - 1) } catch (e: Boom) { return 0 }
}
tailrec fun goodTop(n: Int): Int { if (n <= 0) return 0; return goodTop(n - 1) }
fun nonTailrec(n: Int): Int { if (n <= 0) return 0; try { return nonTailrec(n - 1) } catch (e: Boom) { return 0 } }
class Worker {
    tailrec fun badMethod(n: Int): Int { if (n <= 0) return 0; try { return badMethod(n - 1) } catch (e: Boom) { return 0 } }
}
fun anonHolder() {
    val obj = object {
        tailrec fun ignoredInAnon(n: Int): Int { if (n <= 0) return 0; try { return ignoredInAnon(n - 1) } catch (e: Boom) { return 0 } }
    }
}
"#;
    let diags = file_diags(source);
    let hits = matching(&diags, DiagnosticKind::KTailRecursionInTry);
    assert_eq!(hits.len(), 2);
    assert_eq!(snippet(source, hits[0]), "badTop(n - 1)");
    assert_eq!(snippet(source, hits[1]), "badMethod(n - 1)");

    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let cfg = DiagnosticsConfig::builder(
        BTreeSet::from([DiagnosticKind::KTailRecursionInTry.code().to_string()]),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .new(db.db());
    db.db_mut().set_diagnostics_config(cfg);
    let disabled = file_flow_diagnostics(db.db(), file);
    assert!(matching(disabled.as_ref(), DiagnosticKind::KTailRecursionInTry).is_empty());
}

#[test]
fn clean_parse_gate_preserves_da_and_suppresses_path_diagnostics_on_malformed_body() {
    let source = r#"
fun broken(b: Boolean): Int {
    val uninit: Int
    val immutable = 1; immutable = 2
    val read = uninit
    when (b) { true -> {} }
    val brokenExpr = (1 + )
    return 0
    val afterReturn = 1
}
"#;
    let diags = file_diags_all_checks(source);
    assert_eq!(
        names_of(&diags, DiagnosticKind::KUninitializedVariable),
        ["uninit"]
    );
    assert_eq!(
        names_of(&diags, DiagnosticKind::KValReassignment),
        ["immutable"]
    );
    assert!(matching(&diags, DiagnosticKind::KNoElseInWhen).is_empty());
    assert!(matching(&diags, DiagnosticKind::KUnreachableCode).is_empty());
    assert!(matching(&diags, DiagnosticKind::KNoReturnInFunctionWithBlockBody).is_empty());
}

#[test]
fn kotlin_liveness_warnings_require_wextra_and_ignore_underscore() {
    let source = r#"
data class Pair2(val a: Int, val b: Int)
fun locals(p: Pair2): Int {
    val unused = 1
    val (_, kept) = p
    var neverRead = 0; neverRead = 3
    var overwritten = 10; overwritten = 20
    return overwritten + kept
}
"#;
    let default_diags = file_diags(source);
    assert!(matching(&default_diags, DiagnosticKind::KUnusedVariable).is_empty());
    assert!(matching(&default_diags, DiagnosticKind::KVariableNeverRead).is_empty());
    assert!(matching(&default_diags, DiagnosticKind::KAssignedValueIsNeverRead).is_empty());
    assert!(
        matching(
            &default_diags,
            DiagnosticKind::KVariableInitializerIsRedundant
        )
        .is_empty()
    );

    let wextra_diags = file_diags_with_wextra(source);
    assert_eq!(
        names_of(&wextra_diags, DiagnosticKind::KUnusedVariable),
        ["unused"]
    );
    assert_eq!(
        names_of(&wextra_diags, DiagnosticKind::KVariableNeverRead),
        ["neverRead"]
    );
    assert_eq!(
        names_of(&wextra_diags, DiagnosticKind::KAssignedValueIsNeverRead),
        ["neverRead"]
    );
    assert_eq!(
        names_of(
            &wextra_diags,
            DiagnosticKind::KVariableInitializerIsRedundant
        ),
        ["overwritten"]
    );
}

#[test]
fn incremental_edit_updates_flow_diagnostics_and_matches_per_function_query() {
    let v1 = "fun compute(c: Boolean): Int { val x: Int; if (c) { x = 1 }; if (c) { return x } }\n";
    let (mut db, file) = TestDb::single_kotlin(v1);
    db.seal_workspace();

    let func = file_functions(db.db(), file)[0];
    let per_func = flow_diagnostics(db.db(), func);
    let per_file = file_flow_diagnostics(db.db(), file);
    assert_eq!(per_func.as_ref(), per_file.as_ref());
    assert_eq!(
        names_of(per_func.as_ref(), DiagnosticKind::KUninitializedVariable),
        ["x"]
    );
    assert_eq!(
        args_of(
            per_func.as_ref(),
            DiagnosticKind::KNoReturnInFunctionWithBlockBody
        ),
        vec![vec!["compute", "Int"]]
    );

    let v2 = "fun compute(c: Boolean): Int { val x: Int; if (c) { x = 1 } else { x = 2 }; x = 3; return x }\n";
    db.set_file_text(file, v2);
    let func_v2 = file_functions(db.db(), file)[0];
    let after = flow_diagnostics(db.db(), func_v2);
    assert!(matching(after.as_ref(), DiagnosticKind::KUninitializedVariable).is_empty());
    assert!(
        matching(
            after.as_ref(),
            DiagnosticKind::KNoReturnInFunctionWithBlockBody
        )
        .is_empty()
    );
    assert_eq!(
        names_of(after.as_ref(), DiagnosticKind::KValReassignment),
        ["x"]
    );
}
