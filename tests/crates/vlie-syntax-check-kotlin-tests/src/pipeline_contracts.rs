// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cross-check registry, filtering, determinism, independence, and recovery
//! contracts over [`vlie_syntax_check_kotlin::all_checks`].

use vlie_ast_kotlin::parse_kotlin;
use vlie_core::{FileId, KotlinVersion, Language, TargetVersions};
use vlie_diagnostics::{Diagnostic, DiagnosticKind as D};
use vlie_syntax::analysis::{ParentMap, run_checks, run_enabled_checks};
use vlie_syntax::parser::{AstNode, ParseMode};
use vlie_syntax_check_kotlin::all_checks;

fn diagnostic_keys(diags: &[Diagnostic]) -> Vec<(D, usize, usize, Vec<String>)> {
    diags
        .iter()
        .map(|d| {
            (
                d.kind,
                usize::from(d.range.start()),
                usize::from(d.range.end()),
                d.args.iter().map(|a| a.to_string()).collect(),
            )
        })
        .collect()
}

#[test]
fn non_kotlin_languages_skip_every_kotlin_syntax_check() {
    let source = "public private class C { companion object A {}; companion object B {} }";
    let parse = parse_kotlin(source, ParseMode::Full);
    let root = parse.tree().syntax().clone();
    let parents = ParentMap::build(&root);

    let kotlin = run_checks(
        &root,
        &parents,
        FileId::new(0),
        Language::Kotlin,
        all_checks(),
        TargetVersions::default(),
    );
    assert!(!kotlin.is_empty());

    let java = run_checks(
        &root,
        &parents,
        FileId::new(0),
        Language::Java,
        all_checks(),
        TargetVersions::default(),
    );
    assert!(java.is_empty(), "{java:?}");
}

#[test]
fn run_enabled_checks_skips_disabled_single_and_multi_code_checks() {
    let source = r#"
public private class C {
    abstract fun f() {}
    val x: Int = 1
        set(v) {}
    lateinit val y: String = "a"
}
fun g() {
    loop@ while (true) { loop@ while (true) {} }
    (a) = 1
}
"#;
    let parse = parse_kotlin(source, ParseMode::Full);
    let root = parse.tree().syntax().clone();
    let parents = ParentMap::build(&root);
    let versions = TargetVersions::default();

    // Disabling all codes suppresses every check.
    let none = run_enabled_checks(
        &root,
        &parents,
        FileId::new(0),
        Language::Kotlin,
        all_checks(),
        versions,
        &|_| false,
    );
    assert!(none.is_empty(), "{none:?}");

    // Enabling only one single-code check runs only that check.
    let only_wrapped = run_enabled_checks(
        &root,
        &parents,
        FileId::new(0),
        Language::Kotlin,
        all_checks(),
        versions,
        &|kind| kind == D::KWrappedLhsInAssignment,
    );
    assert_eq!(only_wrapped.len(), 1);
    assert_eq!(only_wrapped[0].kind, D::KWrappedLhsInAssignment);

    // Enabling one code of PropertyDeclCheck runs PropertyDeclCheck (and skips ModifierListCheck/FunDeclCheck).
    let prop_only = run_enabled_checks(
        &root,
        &parents,
        FileId::new(0),
        Language::Kotlin,
        all_checks(),
        versions,
        &|kind| kind == D::KValWithSetter,
    );
    assert!(prop_only.iter().any(|d| d.kind == D::KValWithSetter));
    assert!(
        !prop_only
            .iter()
            .any(|d| d.kind == D::KConflictingModifiers || d.kind == D::KAbstractFunctionWithBody)
    );
}

#[test]
fn full_check_dispatch_is_deterministic_and_matches_union_of_individual_checks() {
    let source = r#"
import kotlin.contracts.*
open enum class E<T> public constructor(val n: Int) {
    A(1, 2);
    constructor() : super()
}
data class D(x: Int, vararg val ys: Int) {
    fun component1() = x
}
fun interface F {
    fun <T> a(x: Int = 1)
    fun b()
    val p: Int
}
annotation class Ann : Marker {
    fun bad() {}
}
open value class V(var x: Int) {
    val field = 1
    val del by lazy { 1 }
}
class C : Base(1) {
    companion object A {}
    companion object B {}
    constructor() : super(1) {}
    abstract fun f() {}
    external fun g() = 1
    val x: Int = 1
        set(v) {}
    const val k: Int
    lateinit val l: String = "s"
    val z get(p: Int) = p
}
fun demo(val a: Int, vararg b: Int, vararg c: Int, noinline fn: () -> Unit) contract [returns()] {
    val <T> local = 9223372036854775808
    val s = $$"$$a"
    val arr = [1, 2]
    typealias Local = Int
    val (p, q)
    val u = when { 1, 2 -> 3 }
    val e = when {}
    val i = if (true) 1
    val sup = super
    val asgn = (a = 1)
    (a) = 2
    1 = 2
    ++1
    a@ b@ while (true) {
        loop@ while (true) { loop@ while (true) {} }
        break@missing
        return@a
    }
    break
}
fun expr() = return 1
val topReturn = return 2
"#;
    let parse = parse_kotlin(source, ParseMode::Full);
    let root = parse.tree().syntax().clone();
    let parents = ParentMap::build(&root);
    let versions = TargetVersions {
        kotlin: KotlinVersion::V2_0,
        ..Default::default()
    };

    let combined_first = run_checks(
        &root,
        &parents,
        FileId::new(0),
        Language::Kotlin,
        all_checks(),
        versions,
    );
    let combined_second = run_checks(
        &root,
        &parents,
        FileId::new(0),
        Language::Kotlin,
        all_checks(),
        versions,
    );
    assert_eq!(
        diagnostic_keys(&combined_first),
        diagnostic_keys(&combined_second)
    );
    assert!(combined_first.len() >= 30, "{}", combined_first.len());

    // Running every check individually and sorting must match the single-pass dispatch exactly.
    let mut union = Vec::new();
    for check in all_checks() {
        union.extend(run_checks(
            &root,
            &parents,
            FileId::new(0),
            Language::Kotlin,
            std::slice::from_ref(check),
            versions,
        ));
    }
    union.sort_by(|a, b| {
        a.range
            .start()
            .cmp(&b.range.start())
            .then_with(|| a.code().cmp(b.code()))
    });
    assert_eq!(diagnostic_keys(&combined_first), diagnostic_keys(&union));

    // KotlinScript produces the exact same sorted diagnostics on the same tree.
    let script = run_checks(
        &root,
        &parents,
        FileId::new(0),
        Language::KotlinScript,
        all_checks(),
        versions,
    );
    assert_eq!(diagnostic_keys(&combined_first), diagnostic_keys(&script));
}

#[test]
fn all_checks_never_panic_on_empty_unicode_truncated_and_deeply_nested_inputs() {
    let inputs = [
        "",
        "   \n\t// comment only\n/* block */",
        "class",
        "data class (",
        "enum class { , , }",
        "fun interface",
        "annotation class : ",
        "value class (",
        "fun f() = when (val) { else -> ",
        "fun f() { while (",
        "fun f() { do ",
        "fun f() { for (",
        "fun f() { return@ ",
        "fun f() { break@ ",
        "val x = 0x",
        "val x = 0b",
        "val x = $$\"\"\"",
        "import kotlin.contracts.*\nfun f() contract [",
        "val 😀 = \"🦀$😀\"\nfun `🚀`() = return@`🚀` 1",
        &format!(
            "fun deep() = {}when {{}}{}",
            "if (true) ".repeat(64),
            " else 0".repeat(64)
        ),
        &format!("fun nested() {{ {} }}", "a@ ".repeat(64)),
    ];
    let versions = TargetVersions {
        kotlin: KotlinVersion::V2_0,
        ..Default::default()
    };
    for source in inputs {
        let parse = parse_kotlin(source, ParseMode::Full);
        let root = parse.tree().syntax().clone();
        let parents = ParentMap::build(&root);
        for language in [Language::Kotlin, Language::KotlinScript] {
            let diagnostics = run_checks(
                &root,
                &parents,
                FileId::new(0),
                language,
                all_checks(),
                versions,
            );
            // Every emitted range must fall within the source byte bounds.
            for diagnostic in diagnostics {
                assert!(
                    usize::from(diagnostic.range.end()) <= source.len(),
                    "{language:?} {source:?}: {diagnostic:?}"
                );
            }
        }
    }
}

#[test]
fn every_registered_check_produces_expected_code_on_empty_tree_without_panic() {
    let parse = parse_kotlin("", ParseMode::Full);
    let root = parse.tree().syntax().clone();
    let parents = ParentMap::build(&root);
    let diagnostics = run_checks(
        &root,
        &parents,
        FileId::new(0),
        Language::Kotlin,
        all_checks(),
        TargetVersions::default(),
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(all_checks().len(), 59);
}
