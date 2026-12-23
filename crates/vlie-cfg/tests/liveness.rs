// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Liveness through the flow query: the unused-local and dead-store
//! diagnostics (J50002, J50003, K29001–K29004) each language's own graph
//! reports, and how configuration turns them and K20003 on, off and up
//! (REQ-8583, REQ-8587).

use vlie_cfg::flow_diagnostics;
use vlie_common::{Category, Language, Severity};
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_salsa::{DiagnosticsConfig, TestDb};

/// The liveness codes, each turned on at its own level.
const LIVENESS: [(&str, Severity); 6] = [
    ("J50002", Severity::Warning),
    ("J50003", Severity::Warning),
    ("K29001", Severity::Warning),
    ("K29002", Severity::Warning),
    ("K29003", Severity::Warning),
    ("K29004", Severity::Warning),
];

/// A configuration for [`flow`].
#[derive(Default)]
struct Config<'a> {
    off: &'a [&'a str],
    levels: &'a [(&'a str, Severity)],
    categories: &'a [(Category, Severity)],
    off_categories: &'a [Category],
}

/// One flow diagnostic: its code, the source it marks and the level the
/// configuration resolves it to.
type Finding = (&'static str, String, Option<Severity>);

/// The flow diagnostics of the function named `f` in `src` under `config`,
/// in source order.
fn flow(src: &str, language: Language, config: &Config<'_>) -> Vec<Finding> {
    let mut db = TestDb::new();
    let (sf, _) = match language {
        Language::Java => db.add_java(src),
        _ => db.add_kotlin(src),
    };
    db.seal_workspace();
    let diagnostics = DiagnosticsConfig::new(
        db.db(),
        config.off.iter().map(|c| c.to_string()).collect(),
        config.off_categories.iter().cloned().collect(),
        config
            .levels
            .iter()
            .map(|(c, s)| (c.to_string(), *s))
            .collect(),
        config.categories.iter().cloned().collect(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(diagnostics);
    let funcs = match language {
        Language::Java => collect_java_functions(&db, sf),
        _ => collect_kotlin_functions(&db, sf),
    };
    let wanted = match language {
        Language::Java => ".f",
        _ => "f",
    };
    let (_, func) = funcs
        .iter()
        .find(|(label, _)| label.ends_with(wanted))
        .unwrap_or_else(|| {
            let labels: Vec<_> = funcs.iter().map(|(l, _)| l.as_str()).collect();
            panic!("function `f` not found in {labels:?}")
        });
    let mut found: Vec<_> = flow_diagnostics(db.db(), *func)
        .iter()
        .map(|d| {
            let level = diagnostics.resolve_severity(db.db(), d.kind, d.kind.default_severity());
            // A stage's raw range keeps the trivia before it, which the
            // diagnostics collection trims.
            let text = src[usize::from(d.range.start())..usize::from(d.range.end())].trim();
            (d.range.start(), (d.code(), text.to_string(), level))
        })
        .collect();
    found.sort_by_key(|(start, (code, ..))| (*start, *code));
    found.into_iter().map(|(_, finding)| finding).collect()
}

/// The liveness findings of `f` with every liveness code on, each as its
/// code and the source it marks.
fn liveness(src: &str, language: Language) -> Vec<(&'static str, String)> {
    let config = Config {
        levels: &LIVENESS,
        ..Config::default()
    };
    flow(src, language, &config)
        .into_iter()
        .filter(|(code, ..)| LIVENESS.iter().any(|(c, _)| c == code))
        .map(|(code, text, _)| (code, text))
        .collect()
}

fn java(src: &str) -> Vec<(&'static str, String)> {
    liveness(src, Language::Java)
}

fn kotlin(src: &str) -> Vec<(&'static str, String)> {
    liveness(src, Language::Kotlin)
}

fn at(code: &'static str, text: &str) -> (&'static str, String) {
    (code, text.to_string())
}

// ── Java ────────────────────────────────────────────────────────────────────

#[test]
fn an_unread_local_is_reported_once_whatever_assigns_it() {
    assert_eq!(
        java("class C { void f() { int x = 1; } }"),
        [at("J50002", "x")]
    );
    assert_eq!(
        java("class C { void f() { int x = 1; x = 2; } }"),
        [at("J50002", "x")]
    );
}

#[test]
fn a_compound_assignment_reads_its_local() {
    // `x += 3` reads `x = 2`, while the initializer is overwritten first and
    // nothing reads what `x += 3` writes.
    assert_eq!(
        java("class C { void f() { int x = 1; x = 2; x += 3; } }"),
        [at("J50003", "1"), at("J50003", "x")]
    );
}

#[test]
fn an_overwritten_initializer_is_a_dead_store() {
    assert_eq!(
        java("class C { int f() { int x = 1; x = 2; return x; } }"),
        [at("J50003", "1")]
    );
}

#[test]
fn an_assignment_and_a_declaration_sharing_an_expression_are_judged_apart() {
    assert_eq!(
        java("class C { int f() { int x; int y = x = 1; x = 2; return x + y; } }"),
        [at("J50003", "x")]
    );
    assert_eq!(
        java("class C { int f() { int x; int y = x = 1; y = 2; return x + y; } }"),
        [at("J50003", "x = 1")]
    );
}

#[test]
fn a_read_local_reports_nothing() {
    assert!(java("class C { int f() { int x = 1; return x; } }").is_empty());
}

#[test]
fn branches_and_loops_keep_writes_live() {
    // Each branch's write reaches the read at the join, and a loop's write
    // reaches the next iteration's read.
    assert!(
        java(
            "class C { int f(boolean c, int n) { int x; if (c) x = 1; else x = 2; \
             int s = 0; int i = 0; while (i < n) { s = s + i; i = i + 1; } return x + s; } }"
        )
        .is_empty()
    );
}

#[test]
fn an_increment_whose_value_is_never_read_is_dead() {
    assert_eq!(
        java("class C { int f() { int i = 0; i++; return 1; } }"),
        [at("J50003", "i")]
    );
}

#[test]
fn a_finally_write_is_dead_only_when_every_copy_is() {
    // The `finally` body is lowered once per way control leaves the `try`:
    // the copy before `return x` reads its write, so the write is live,
    // while the initializer is overwritten on every path.
    assert_eq!(
        java(
            "class C { int f(boolean c) { int x = 0; \
             try { if (c) return 1; } finally { x = 2; } return x; } }"
        ),
        [at("J50003", "0")]
    );
}

#[test]
fn a_handler_reads_the_values_a_try_body_may_leave_with() {
    // `g()` may throw after `x = 1`, and the handler reads `x`.
    assert!(
        java(
            "class C { void g() {} int f() { int x = 0; \
             try { x = 1; g(); x = 2; } catch (RuntimeException e) { return x + e.hashCode(); } \
             return 0; } }"
        )
        .is_empty()
    );
}

#[test]
fn a_try_body_kills_what_no_handler_reads() {
    // Nothing the `finally` reads is carried out by an exception, so the
    // initializer is overwritten before any read on every path.
    assert_eq!(
        java("class C { int f() { try { int x = 0; x = 1; return x; } finally {} } }"),
        [at("J50003", "0")]
    );
}

#[test]
fn dead_code_declares_no_local_and_its_reads_count() {
    assert!(java("class C { void f() { return; int y = 1; } }").is_empty());
    // `x` is read only after the `return`; it isn't reported unread, nor its
    // initializer dead, because the dead read can't be weighed.
    assert!(java("class C { void g(int a) {} void f() { int x = 1; return; g(x); } }").is_empty());
}

#[test]
fn a_switch_group_local_is_declared_only_where_its_declaration_runs() {
    // `dead` is in scope from the switch's entry, where its assignment state
    // resets, but only dead code declares it.
    assert!(
        java("class C { void f(int n) { switch (n) { case 0: return; int dead = 1; default: } } }")
            .is_empty()
    );
}

#[test]
fn operands_are_read_in_evaluation_order() {
    // `o::hashCode` evaluates `o` where the reference appears (JLS 15.13.3),
    // `o.new Inner()` its outer instance (JLS 15.9.4), and `a[i] = (i = 1)`
    // its index before the right-hand side writes `i` (JLS 15.26.1).
    assert!(
        java("class C { Runnable f() { Object o = new Object(); return o::hashCode; } }")
            .is_empty()
    );
    assert!(
        java("class C { class Inner {} Object f() { C o = new C(); return o.new Inner(); } }")
            .is_empty()
    );
    assert!(java("class C { int f(int[] a) { int i = 0; a[i] = (i = 1); return i; } }").is_empty());
}

#[test]
fn a_for_each_iterator_is_no_name_a_source_local_can_spell() {
    // `$iter` is a Java identifier, and it names the local declared here,
    // not the iterator the loop desugars to.
    assert!(
        java(
            "class C { int f(java.util.List<Integer> xs) { int $iter = 5; \
             for (int x : xs) {} return $iter; } }"
        )
        .is_empty()
    );
}

// ── Kotlin ──────────────────────────────────────────────────────────────────

#[test]
fn a_lambda_capture_keeps_every_write_live() {
    // The lambda may run after `z = 3`, whenever it is called.
    assert!(
        kotlin(
            "fun use(a: Any?) {}\nfun call(h: () -> Unit) { h() }\n\
             fun f() { var z = 1; val g = { use(z) }; z = 3; call(g) }"
        )
        .is_empty()
    );
}

#[test]
fn lambda_bodies_read_and_declare_locals() {
    // `q` is read inside the lambda, and `inner` is the lambda's own local
    // that nothing reads.
    assert_eq!(
        kotlin(
            "fun use(a: Any?) {}\nfun call(h: () -> Unit) { h() }\n\
             fun f() { val q = 1; val g = { val inner = 2; use(q) }; call(g) }"
        ),
        [at("K29001", "inner")]
    );
}

#[test]
fn a_local_only_a_lambda_writes_is_never_read() {
    // kotlinc reports the local and the lambda's assignment alike.
    assert_eq!(
        kotlin("fun f(): () -> Unit { var x = 0; return { x = 1 } }"),
        [at("K29002", "x"), at("K29003", "x")]
    );
}

#[test]
fn a_dead_when_arm_declares_no_local() {
    // `dead` is in scope from the `when`'s entry, where its assignment state
    // resets, but only dead code declares it.
    assert!(
        kotlin(
            "fun f(n: Int) {\n    when (n) {\n        0 -> { return; val dead = 1 }\n        \
             else -> return\n    }\n}\n"
        )
        .is_empty()
    );
}

#[test]
fn a_call_reads_the_local_whose_invoke_it_calls() {
    assert!(kotlin("fun f() { val g = { 1 }; g() }").is_empty());
    // The call before the local's declaration calls the function, and the
    // local nothing reads after is unused.
    assert_eq!(
        kotlin("fun make() = 1\nfun f() { val make = make() }"),
        [at("K29001", "make")]
    );
    // A function value reassigned before its call never had its initializer
    // read.
    assert_eq!(
        kotlin("fun f() { var h = { 1 }; h = { 2 }; h() }"),
        [at("K29004", "{ 1 }")]
    );
}

#[test]
fn a_local_function_default_reads_its_template_references() {
    assert!(
        kotlin(
            "fun f() {\n    val name = \"a\"\n    fun g(s: String = \"$name\") = s\n    g()\n}\n"
        )
        .is_empty()
    );
}

#[test]
fn a_try_body_kills_what_no_finally_reads() {
    assert_eq!(
        kotlin(
            "fun f(): Int {\n    try {\n        var x = 0\n        x = 1\n        return x\n    } finally {\n    }\n}\n"
        ),
        [at("K29004", "0")]
    );
}

#[test]
fn a_for_iterator_is_no_name_a_backtick_local_can_spell() {
    assert!(
        kotlin(
            "fun f(xs: List<Int>): Int {\n    val `$iter` = 5\n    var s = 0\n    \
             for (x in xs) { s += `$iter` }\n    return s\n}\n"
        )
        .is_empty()
    );
}

#[test]
fn a_compound_assignment_writes_its_local_through_the_value_operator() {
    // `plusAssign` takes no `Int`, so `n += 1` is `n = n.plus(1)`, and
    // nothing reads what it writes.
    assert_eq!(
        kotlin(
            "class Num {\n    operator fun plusAssign(s: String) {}\n    \
             operator fun plus(n: Int): Num = this\n}\n\
             fun f() {\n    var n = Num()\n    n += 1\n}\n"
        ),
        [at("K29003", "n")]
    );
    // An extension `plusAssign` mutates the receiver and writes nothing.
    assert!(
        kotlin(
            "class Box\noperator fun Box.plusAssign(n: Int) {}\n\
             fun f() {\n    var b = Box()\n    b += 1\n}\n"
        )
        .is_empty()
    );
}

#[test]
fn a_val_compound_assignment_through_the_value_operator_reassigns_it() {
    let found = flow(
        "class Num {\n    operator fun plusAssign(s: String) {}\n    \
         operator fun plus(n: Int): Num = this\n}\n\
         fun f() {\n    val n = Num()\n    n += 1\n}\n",
        Language::Kotlin,
        &Config::default(),
    );
    assert!(
        found
            .iter()
            .any(|(code, text, _)| *code == "K21002" && text == "n += 1"),
        "{found:?}"
    );
}

// ── Configuration (REQ-8587) ────────────────────────────────────────────────

const UNUSED_AND_UNREACHABLE: &str =
    "fun f(): Int {\n    val unused = 1\n    return 2\n    val dead = 3\n}\n";

fn codes_and_levels(found: Vec<Finding>) -> Vec<(&'static str, Option<Severity>)> {
    let mut out: Vec<_> = found
        .into_iter()
        .map(|(code, _, level)| (code, level))
        .collect();
    out.sort();
    out
}

#[test]
fn liveness_warnings_are_off_until_configured() {
    assert_eq!(
        codes_and_levels(flow(
            UNUSED_AND_UNREACHABLE,
            Language::Kotlin,
            &Config::default()
        )),
        [("K20003", Some(Severity::Warning))]
    );
}

#[test]
fn configuration_overrides_and_disables_each_code() {
    // Turning K29001 on at error level and K20003 off.
    let config = Config {
        off: &["K20003"],
        levels: &[("K29001", Severity::Error)],
        ..Config::default()
    };
    assert_eq!(
        codes_and_levels(flow(UNUSED_AND_UNREACHABLE, Language::Kotlin, &config)),
        [("K29001", Some(Severity::Error))]
    );
    // Turning K20003 up to error and K29001 on at its own level.
    let config = Config {
        levels: &[("K20003", Severity::Error), ("K29001", Severity::Warning)],
        ..Config::default()
    };
    assert_eq!(
        codes_and_levels(flow(UNUSED_AND_UNREACHABLE, Language::Kotlin, &config)),
        [
            ("K20003", Some(Severity::Error)),
            ("K29001", Some(Severity::Warning))
        ]
    );
}

#[test]
fn one_liveness_code_on_leaves_its_siblings_off() {
    let config = Config {
        levels: &[("K29002", Severity::Warning)],
        ..Config::default()
    };
    let found = flow(
        "fun f() {\n    val a = 1\n    var b = 2\n    b = 3\n}\n",
        Language::Kotlin,
        &config,
    );
    assert_eq!(
        codes_and_levels(found),
        [("K29002", Some(Severity::Warning))]
    );
}

#[test]
fn a_category_relevels_or_disables_a_theme_but_turns_no_code_on() {
    let theme = Category::UnusedAndRedundantCodeWarnings;
    // A level for the theme alone leaves its default-off codes off.
    let config = Config {
        categories: &[(theme.clone(), Severity::Error)],
        ..Config::default()
    };
    assert_eq!(
        codes_and_levels(flow(UNUSED_AND_UNREACHABLE, Language::Kotlin, &config)),
        [("K20003", Some(Severity::Warning))]
    );
    // A code turned on takes its own level over its theme's.
    let config = Config {
        levels: &[("K29001", Severity::Warning)],
        categories: &[(theme.clone(), Severity::Error)],
        ..Config::default()
    };
    assert_eq!(
        codes_and_levels(flow(UNUSED_AND_UNREACHABLE, Language::Kotlin, &config)),
        [
            ("K20003", Some(Severity::Warning)),
            ("K29001", Some(Severity::Warning))
        ]
    );
    // A code turned on outranks its disabled theme.
    let config = Config {
        levels: &[("K29001", Severity::Warning)],
        off_categories: std::slice::from_ref(&theme),
        ..Config::default()
    };
    assert_eq!(
        codes_and_levels(flow(UNUSED_AND_UNREACHABLE, Language::Kotlin, &config)),
        [
            ("K20003", Some(Severity::Warning)),
            ("K29001", Some(Severity::Warning))
        ]
    );
    // Disabling the theme turns off its codes that no rule gives a level.
    let config = Config {
        off_categories: &[theme],
        ..Config::default()
    };
    assert_eq!(
        codes_and_levels(flow(UNUSED_AND_UNREACHABLE, Language::Kotlin, &config)),
        [("K20003", Some(Severity::Warning))]
    );
}
