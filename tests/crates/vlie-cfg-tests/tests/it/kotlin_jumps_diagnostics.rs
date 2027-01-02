// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Exhaustive public-API contract tests for Kotlin jump diagnostics
//! (`kotlin_jumps` via `vlie_cfg_queries::flow_diagnostics` and
//! `file_flow_diagnostics`).

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_cfg_queries::{file_flow_diagnostics, flow_diagnostics};
use vlie_core::{KotlinFeatures, KotlinVersion, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::file_functions;
use vlie_salsa::{
    Compilation, CompilationId, FileCompilations, KotlincOptions, LanguageVersions, TestDb,
};

fn file_diags(source: &str) -> Vec<Diagnostic> {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    file_flow_diagnostics(db.db(), file).to_vec()
}

fn file_diags_with_versions(source: &str, versions: TargetVersions) -> Vec<Diagnostic> {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let lv = LanguageVersions::new(db.db(), BTreeMap::new(), versions);
    db.db_mut().set_language_versions(lv);
    file_flow_diagnostics(db.db(), file).to_vec()
}

fn file_diags_with_kotlinc_args(source: &str, args: &[&str]) -> Vec<Diagnostic> {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let file_id = file.file_id(db.db());
    let owned: Vec<String> = args.iter().map(|s| (*s).to_string()).collect();
    let comp = CompilationId {
        module: "m".into(),
        name: "main".into(),
    };
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(file_id, comp.clone())]),
        BTreeMap::from([(
            comp,
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(&owned))),
                ..Default::default()
            },
        )]),
    );
    db.db_mut().set_file_compilations(table);
    file_flow_diagnostics(db.db(), file).to_vec()
}

fn matching(diags: &[Diagnostic], kind: DiagnosticKind) -> Vec<&Diagnostic> {
    diags.iter().filter(|d| d.kind == kind).collect()
}

fn snippet<'a>(source: &'a str, diag: &Diagnostic) -> &'a str {
    let start: usize = diag.range.start().into();
    let end: usize = diag.range.end().into();
    source[start..end].trim()
}

fn hits_of<'a>(source: &'a str, diags: &[Diagnostic], kind: DiagnosticKind) -> Vec<&'a str> {
    matching(diags, kind)
        .into_iter()
        .map(|d| snippet(source, d))
        .collect()
}

fn has_any_jump_diag(diags: &[Diagnostic]) -> bool {
    diags.iter().any(|d| {
        matches!(
            d.kind,
            DiagnosticKind::KNonLocalBreakInNonInlineLambda
                | DiagnosticKind::KNonLocalContinueInNonInlineLambda
                | DiagnosticKind::KBreakContinueInInlineLambdaBelowMinVersion
                | DiagnosticKind::KReturnNotAllowed
                | DiagnosticKind::KReturnInFunctionWithExpressionBody
        )
    })
}

// ── break & continue: direct loops, when, and syntax-owned cases ───────────

#[test]
fn break_and_continue_in_while_do_while_for_nested_and_when_are_valid() {
    let source = r#"
fun loops(c: Boolean, items: List<Int>, x: Int) {
    while (c) { if (x == 0) continue; if (x == 1) break }
    do { if (x == 2) continue; break } while (c)
    for (item in items) { if (item == 0) continue; if (item < 0) break }
    outer@ while (c) {
        for (item in items) {
            if (item == 1) continue@outer
            if (item == 2) break@outer
        }
    }
    while (c) {
        when (x) { 1 -> break; 2 -> continue; else -> {} }
    }
}
"#;
    assert!(!has_any_jump_diag(&file_diags(source)));
    let v20 = TargetVersions {
        kotlin: KotlinVersion::V2_0,
        ..TargetVersions::default()
    };
    assert!(!has_any_jump_diag(&file_diags_with_versions(source, v20)));
}

#[test]
fn break_and_continue_outside_loop_unresolved_or_non_loop_label_skip_lambda_jump_diags() {
    let source = r#"
fun runNonInline(block: () -> Unit) = block()
fun syntaxOwnedJumps(c: Boolean) {
    break
    continue
    while (c) {
        break@nope
        continue@nope
        lbl@ if (c) { break@lbl }
        nonLoop@ runNonInline { break@nonLoop; continue@nonLoop }
    }
}
"#;
    assert!(!has_any_jump_diag(&file_diags(source)));
}

// ── break & continue across lambdas and version gate (K19010/K19011/K27013) ─

#[test]
fn break_and_continue_across_non_inline_noinline_crossinline_and_standalone_lambdas() {
    let source = r#"
fun runNonInline(block: () -> Unit) = block()
inline fun runNoinline(noinline block: () -> Unit) = block()
inline fun runCrossinline(crossinline block: () -> Unit) = block()

fun opaqueLambdas(c: Boolean) {
    while (c) {
        { break }();
        { continue }();
        runNonInline { break }
        runNonInline { continue }
        runNoinline { break }
        runNoinline { continue }
        runCrossinline { break }
        runCrossinline { continue }
    }
}
"#;
    let diags = file_diags(source);
    assert_eq!(
        hits_of(
            source,
            &diags,
            DiagnosticKind::KNonLocalBreakInNonInlineLambda
        ),
        vec!["break", "break", "break", "break"]
    );
    assert_eq!(
        hits_of(
            source,
            &diags,
            DiagnosticKind::KNonLocalContinueInNonInlineLambda
        ),
        vec!["continue", "continue", "continue", "continue"]
    );
    assert!(
        matching(
            &diags,
            DiagnosticKind::KBreakContinueInInlineLambdaBelowMinVersion
        )
        .is_empty()
    );
}

#[test]
fn inner_loop_in_non_inline_lambda_allows_unlabeled_jump_but_rejects_labeled_outer_jump() {
    let source = r#"
fun runNonInline(block: () -> Unit) = block()
fun nestedLoops(a: Boolean, b: Boolean) {
    outer@ while (a) {
        runNonInline {
            while (b) { if (a) break; continue }
            while (b) { if (a) break@outer; continue@outer }
        }
    }
}
"#;
    let diags = file_diags(source);
    assert_eq!(
        hits_of(
            source,
            &diags,
            DiagnosticKind::KNonLocalBreakInNonInlineLambda
        ),
        vec!["break@outer"]
    );
    assert_eq!(
        hits_of(
            source,
            &diags,
            DiagnosticKind::KNonLocalContinueInNonInlineLambda
        ),
        vec!["continue@outer"]
    );
}

#[test]
fn break_and_continue_across_inline_lambda_respects_kotlin_version_and_feature_flags() {
    let source = r#"
inline fun runInline(block: () -> Unit) = block()
fun inlineJumps(c: Boolean, x: Int) {
    outer@ while (c) {
        runInline {
            when (x) {
                1 -> break
                2 -> continue
                3 -> break@outer
                4 -> continue@outer
                else -> {}
            }
        }
    }
}
"#;
    assert!(!has_any_jump_diag(&file_diags(source)));
    let v22 = TargetVersions {
        kotlin: KotlinVersion::V2_2,
        ..TargetVersions::default()
    };
    assert!(!has_any_jump_diag(&file_diags_with_versions(source, v22)));

    for minor in [KotlinVersion::V2_0, KotlinVersion::V2_1] {
        let ver = TargetVersions {
            kotlin: minor,
            ..TargetVersions::default()
        };
        let diags = file_diags_with_versions(source, ver);
        assert_eq!(
            hits_of(
                source,
                &diags,
                DiagnosticKind::KBreakContinueInInlineLambdaBelowMinVersion
            ),
            vec!["break", "continue", "break@outer", "continue@outer"]
        );
    }

    let v20_opt_in = TargetVersions {
        kotlin: KotlinVersion::V2_0,
        kotlin_features: KotlinFeatures::default().with("BreakContinueInInlineLambdas", true),
        ..TargetVersions::default()
    };
    assert!(!has_any_jump_diag(&file_diags_with_versions(
        source, v20_opt_in
    )));

    let cli_opt_in = file_diags_with_kotlinc_args(
        source,
        &["-language-version=2.1", "-Xnon-local-break-continue"],
    );
    assert!(!has_any_jump_diag(&cli_opt_in));

    let cli_disabled = file_diags_with_kotlinc_args(
        source,
        &[
            "-language-version=2.5",
            "-XXLanguage:-BreakContinueInInlineLambdas",
        ],
    );
    assert_eq!(
        matching(
            &cli_disabled,
            DiagnosticKind::KBreakContinueInInlineLambdaBelowMinVersion
        )
        .len(),
        4
    );
}

#[test]
fn mixed_inline_and_non_inline_nesting_reports_non_inline_even_below_min_version() {
    let source = r#"
inline fun runInline(block: () -> Unit) = block()
fun runNonInline(block: () -> Unit) = block()
fun mixedNesting(c: Boolean) {
    while (c) {
        runInline { runNonInline { break } }
        runNonInline { runInline { continue } }
    }
}
"#;
    let v20 = TargetVersions {
        kotlin: KotlinVersion::V2_0,
        ..TargetVersions::default()
    };
    let diags = file_diags_with_versions(source, v20);
    assert_eq!(
        hits_of(
            source,
            &diags,
            DiagnosticKind::KNonLocalBreakInNonInlineLambda
        ),
        vec!["break"]
    );
    assert_eq!(
        hits_of(
            source,
            &diags,
            DiagnosticKind::KNonLocalContinueInNonInlineLambda
        ),
        vec!["continue"]
    );
    assert!(
        matching(
            &diags,
            DiagnosticKind::KBreakContinueInInlineLambdaBelowMinVersion
        )
        .is_empty()
    );
}

#[test]
fn break_and_continue_do_not_cross_local_fun_anonymous_fun_local_class_or_object() {
    let source = r#"
inline fun runInline(block: () -> Unit) = block()
fun boundaries(c: Boolean) {
    while (c) {
        fun localFun() { break; continue }
        val anon = fun() { break }
        runInline(fun() { continue })
        class LocalClass { fun m() { break } }
        val obj = object { fun m() { continue } }
    }
}
"#;
    let v20 = TargetVersions {
        kotlin: KotlinVersion::V2_0,
        ..TargetVersions::default()
    };
    assert!(!has_any_jump_diag(&file_diags(source)));
    assert!(!has_any_jump_diag(&file_diags_with_versions(source, v20)));
}

// ── return: functions, accessors, lambdas, labels (K19009 / K20002) ────────

#[test]
fn bare_return_in_functions_accessors_constructors_and_function_expressions_is_valid() {
    let source = r#"
fun runNonInline(block: () -> Unit) = block()
inline fun runCrossinline(crossinline block: () -> Unit) = block()
inline fun runNoinline(noinline block: () -> Unit) = block()

class Sample(val x: Int) {
    constructor(a: Int, b: Int) : this(a + b) { if (a < 0) return }
    var prop: Int = 0
        get() { return field }
        set(value) { if (value < 0) return; field = value }
}

fun regular(c: Boolean): Int {
    fun local(): Int { return 1 }
    val anon = fun(): Int { return 2 }
    runNonInline(fun() { return })
    runCrossinline(fun() { return })
    runNoinline(fun() { return })
    if (c) return local()
    return anon()
}
"#;
    assert!(!has_any_jump_diag(&file_diags(source)));
}

#[test]
fn bare_non_local_return_allowed_in_inline_and_rejected_in_opaque_lambdas() {
    let source = r#"
inline fun runInline(block: () -> Unit) = block()
inline fun runInlineNamed(flag: Boolean, block: () -> Unit) = block()
fun runNonInline(block: () -> Unit) = block()
inline fun runNoinline(noinline block: () -> Unit) = block()
inline fun runCrossinline(crossinline block: () -> Unit) = block()

fun validInlineReturns(c: Boolean): Int {
    runInline { if (c) return 1 }
    runInline { runInline { return 2 } }
    runInlineNamed(block = { return 3 }, flag = c)
    fun inner(): Int { runInline { return 4 }; return 5 }
    try { inner() } finally { runInline { if (c) return 6 } }
    return 0
}

fun invalidOpaqueReturns(c: Boolean) {
    { return }()
    runNonInline { return }
    runNoinline { return }
    runCrossinline { return }
    runInline { runNonInline { return } }
    runNonInline { runInline { while (c) { return } } }
}
"#;
    let diags = file_diags(source);
    assert_eq!(
        hits_of(source, &diags, DiagnosticKind::KReturnNotAllowed),
        vec!["return", "return", "return", "return", "return", "return"]
    );
}

#[test]
fn labeled_returns_for_explicit_implicit_function_shadowed_and_unresolved_labels() {
    let source = r#"
fun runNonInline(block: () -> Int): Int = block()
inline fun runInline(block: () -> Int): Int = block()
fun outer(): Int {
    val a = runNonInline label@{ return@label 1 }
    val b = runNonInline { return@runNonInline 2 }
    val c = runNonInline { runNonInline { return@runNonInline 3 } }
    val anon = myAnon@fun(): Int { return@myAnon 4 }
    val toNamedInline = runInline { return@outer 5 }
    val toGhost = runNonInline { return@ghost 6 }
    loop@ while (false) { return@loop }
    return a + b + c + anon() + toNamedInline + toGhost
}
"#;
    assert!(!has_any_jump_diag(&file_diags(source)));

    let non_local_labeled = r#"
fun runNonInline(block: () -> Int): Int = block()
fun outer(): Int {
    val bad = runNonInline { return@outer 5 }
    return bad
}
"#;
    assert_eq!(
        hits_of(
            non_local_labeled,
            &file_diags(non_local_labeled),
            DiagnosticKind::KReturnNotAllowed
        ),
        vec!["return@outer 5"]
    );
}

#[test]
fn return_inside_init_block_and_property_initializer_lambdas() {
    let source = r#"
val topProp = { return }()
class InitHost {
    init { return }
    init { { return }() }
}
"#;
    let diags = file_diags(source);
    assert_eq!(
        hits_of(source, &diags, DiagnosticKind::KReturnNotAllowed),
        vec!["return", "return"]
    );
}

#[test]
fn annotated_lambda_arguments_unwrap_transparency_and_scope_annotation_args_outside() {
    let source = r#"
annotation class Tag(val fn: () -> Unit)
inline fun runInline(block: () -> Unit) = block()
fun runNonInline(block: () -> Unit) = block()

fun annotatedArgs() {
    runInline(@Suppress("X") { return })
    runNonInline(@Suppress("X") { return })
    runInline(@Tag({ return }) { return })
    runNonInline(@Tag(runInline { return }) {})
}
"#;
    let diags = file_diags(source);
    assert_eq!(
        hits_of(source, &diags, DiagnosticKind::KReturnNotAllowed),
        vec!["return", "return"]
    );
}

#[test]
fn return_in_expression_body_through_inline_lambda_respects_version_and_explicit_type() {
    let source = r#"
inline fun runInline(block: () -> Unit): Int { block(); return 0 }

fun implicitFn() = runInline { return 1 }
fun explicitFn(): Int = runInline { return 1 }
fun blockFn(): Int { runInline { return 1 }; return 0 }

val implicitGetter get() = runInline { return 1 }
val typedPropGetter: Int get() = runInline { return 1 }
val typedAccessorGetter get(): Int = runInline { return 1 }

fun nestedExpressionBodies() {
    fun implicitLocal() = runInline { return 1 }
    fun explicitLocal(): Int = runInline { return 1 }
    val implicitAnon = fun() = runInline { return 1 }
    val explicitAnon = fun(): Int = runInline { return 1 }
}
"#;
    let v25_diags = file_diags(source);
    assert_eq!(
        hits_of(
            source,
            &v25_diags,
            DiagnosticKind::KReturnInFunctionWithExpressionBody
        ),
        vec!["return 1", "return 1", "return 1", "return 1"]
    );
    assert!(matching(&v25_diags, DiagnosticKind::KReturnNotAllowed).is_empty());

    let v24 = TargetVersions {
        kotlin: KotlinVersion::V2_4,
        ..TargetVersions::default()
    };
    assert!(
        matching(
            &file_diags_with_versions(source, v24),
            DiagnosticKind::KReturnInFunctionWithExpressionBody
        )
        .is_empty()
    );

    let disabled = TargetVersions {
        kotlin: KotlinVersion::V2_5,
        kotlin_features: KotlinFeatures::default()
            .with("AllowReturnInExpressionBodyWithExplicitType", false),
        ..TargetVersions::default()
    };
    assert!(
        matching(
            &file_diags_with_versions(source, disabled),
            DiagnosticKind::KReturnInFunctionWithExpressionBody
        )
        .is_empty()
    );
}

// ── Inlinable functional parameter invocations & forwarding (K19009) ───────

#[test]
fn inlinable_param_invocations_and_forwarding_across_contexts() {
    let source = r#"
inline fun runInline(block: () -> Unit) = block()
inline fun runCrossinline(crossinline block: () -> Unit) = block()
inline fun runNoinline(noinline block: () -> Unit) = block()
fun runNonInline(block: () -> Unit) = block()

inline fun disallowedUses(p: () -> Unit) {
    runNonInline { p() }
    runCrossinline { p.invoke() }
    runNoinline { p() }
    runCrossinline(p)
    runNonInline { runInline(p) }
    runCrossinline { runInline(p) }
    fun local() { runInline(p) }
    val anon = fun() { p() }
    val obj = object { fun call() { runInline(p) } }
    class Local { fun call() { p.invoke() } }
    local(); anon(); obj.call(); Local().call()
}

inline fun allowedUses(
    p: () -> Unit,
    noinline np: () -> Unit,
    crossinline cp: () -> Unit,
    n: Int,
) {
    p()
    p.invoke()
    runInline { p() }
    runInline(p)
    runNonInline(p)
    runNoinline(p)
    runNonInline { np(); cp() }
    runCrossinline(cp)
    val copy = n
}
"#;
    let diags = file_diags(source);
    assert_eq!(
        hits_of(source, &diags, DiagnosticKind::KReturnNotAllowed),
        vec!["p", "p", "p", "p", "p", "p", "p", "p", "p", "p"]
    );
}

#[test]
fn inline_property_and_inline_setter_parameters_enforce_non_local_return_rules() {
    let source = r#"
inline fun runInline(block: () -> Unit) = block()
inline fun runCrossinline(crossinline block: () -> Unit) = block()

inline var wholeInline: () -> Unit
    get() = {}
    set(v) {
        v()
        runInline { v() }
        runCrossinline { v() }
        class Inner { fun go() { v() } }
        Inner().go()
    }

var setterOnlyInline: () -> Unit
    get() = {}
    inline set(v) { v.invoke(); runCrossinline(v) }

var nonInlineProp: () -> Unit
    get() = {}
    set(v) { { v() }() }
"#;
    let diags = file_diags(source);
    assert_eq!(
        hits_of(source, &diags, DiagnosticKind::KReturnNotAllowed),
        vec!["v", "v", "v"]
    );
}

#[test]
fn malformed_body_suppresses_return_not_allowed_checks() {
    let source = r#"
fun runNonInline(block: () -> Unit) = block()
inline fun broken(p: () -> Unit) {
    runNonInline { return; p() }
    val tail = 1 +
}
"#;
    let diags = file_diags(source);
    assert!(matching(&diags, DiagnosticKind::KReturnNotAllowed).is_empty());
}

// ── Incremental edits ──────────────────────────────────────────────────────

#[test]
fn incremental_edit_toggling_inline_crossinline_and_noinline_updates_jump_diagnostics() {
    let make_src = |sig: &str, outer_mod: &str| {
        format!(
            "{sig}\n\
             inline fun acceptCross(crossinline f: () -> Unit) = f()\n\
             fun caller(c: Boolean) {{ while (c) {{ helper {{ if (c) break; return }} }} }}\n\
             inline fun forwarder({outer_mod}p: () -> Unit) {{ acceptCross(p) }}\n"
        )
    };

    let s_inline = make_src("inline fun helper(block: () -> Unit) = block()", "");
    let (mut db, file) = TestDb::single_kotlin(&s_inline);
    db.seal_workspace();

    let caller0 = file_functions(db.db(), file)[2];
    let forwarder0 = file_functions(db.db(), file)[3];
    assert!(!has_any_jump_diag(
        flow_diagnostics(db.db(), caller0).as_ref()
    ));
    assert_eq!(
        matching(
            flow_diagnostics(db.db(), forwarder0).as_ref(),
            DiagnosticKind::KReturnNotAllowed
        )
        .len(),
        1
    );

    let s_non_inline = make_src("fun helper(block: () -> Unit) = block()", "crossinline ");
    db.set_file_text(file, &s_non_inline);
    let caller1 = file_functions(db.db(), file)[2];
    let forwarder1 = file_functions(db.db(), file)[3];
    let c1 = flow_diagnostics(db.db(), caller1);
    assert_eq!(
        matching(c1.as_ref(), DiagnosticKind::KNonLocalBreakInNonInlineLambda).len(),
        1
    );
    assert_eq!(
        matching(c1.as_ref(), DiagnosticKind::KReturnNotAllowed).len(),
        1
    );
    assert!(!has_any_jump_diag(
        flow_diagnostics(db.db(), forwarder1).as_ref()
    ));

    let s_cross = make_src(
        "inline fun helper(crossinline block: () -> Unit) = block()",
        "crossinline ",
    );
    db.set_file_text(file, &s_cross);
    let caller2 = file_functions(db.db(), file)[2];
    let c2 = flow_diagnostics(db.db(), caller2);
    assert_eq!(
        matching(c2.as_ref(), DiagnosticKind::KNonLocalBreakInNonInlineLambda).len(),
        1
    );
    assert_eq!(
        matching(c2.as_ref(), DiagnosticKind::KReturnNotAllowed).len(),
        1
    );

    let s_noinline = make_src(
        "inline fun helper(noinline block: () -> Unit) = block()",
        "noinline ",
    );
    db.set_file_text(file, &s_noinline);
    let caller3 = file_functions(db.db(), file)[2];
    let c3 = flow_diagnostics(db.db(), caller3);
    assert_eq!(
        matching(c3.as_ref(), DiagnosticKind::KNonLocalBreakInNonInlineLambda).len(),
        1
    );
    assert_eq!(
        matching(c3.as_ref(), DiagnosticKind::KReturnNotAllowed).len(),
        1
    );

    db.set_file_text(file, &s_inline);
    let caller4 = file_functions(db.db(), file)[2];
    let forwarder4 = file_functions(db.db(), file)[3];
    assert!(!has_any_jump_diag(
        flow_diagnostics(db.db(), caller4).as_ref()
    ));
    assert_eq!(
        matching(
            flow_diagnostics(db.db(), forwarder4).as_ref(),
            DiagnosticKind::KReturnNotAllowed
        )
        .len(),
        1
    );
}
