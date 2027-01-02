// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `code_actions/import.rs`: Kotlin `K06004` use-site
//! classification (`KT_INFIX_EXPR`, `KT_BINARY_EXPR`, `KT_INDEX_EXPR`,
//! `KT_UNARY_EXPR`, `KT_CALLABLE_REF`, `KT_SUPER_EXPR`, receiver-range
//! diagnostics, nested `KT_CALL_EXPR`), type-name and error-type receivers,
//! and member types inside a class in the file's own package.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_formatter::imports::ImportLayout;
use vlie_ide_code_actions::code_actions::*;
use vlie_salsa::{SourceFile, TestDb, VlieDatabase};

fn range_of(text: &str, needle: &str) -> TextRange {
    let start = text
        .find(needle)
        .unwrap_or_else(|| panic!("needle `{needle}` not found in:\n{text}"));
    TextRange::at(TextSize::from(start as u32), TextSize::of(needle))
}

fn quick_fix_titles(db: &VlieDatabase, file: SourceFile, diagnostic: &Diagnostic) -> Vec<String> {
    code_actions(
        db,
        file,
        None,
        std::slice::from_ref(diagnostic),
        &[],
        &|kind| kind == CodeActionKind::QuickFix,
        &ImportLayout::default,
    )
    .into_iter()
    .map(|action| action.title)
    .collect()
}

fn k_ref(text: &str, snippet: &str, name: &str) -> Diagnostic {
    Diagnostic::with_args(
        DiagnosticKind::KUnresolvedReference,
        range_of(text, snippet),
        [SmolStr::new(name)],
    )
}

#[test]
fn kotlin_unresolved_reference_infix_binary_index_and_unary_sites() {
    let mut db = TestDb::new();
    db.add_kotlin(concat!(
        "package lib\n",
        "class Box\n",
        "infix fun Box.combine(other: Box): Box = this\n",
        "operator fun Box.plus(other: Box): Box = this\n",
        "operator fun Box.get(index: Box): Box = index\n",
        "operator fun Box.unaryMinus(): Box = this\n",
    ));
    let text = concat!(
        "import lib.Box\n",
        "fun f(a: Box, b: Box) {\n",
        "    a combine b\n",
        "    a + b\n",
        "    a[b]\n",
        "    -a\n",
        "}\n",
    );
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();

    // KT_INFIX_EXPR (`a combine b`)
    let infix_titles = quick_fix_titles(db.db(), file, &k_ref(text, "combine", "combine"));
    assert_eq!(infix_titles, vec!["Import 'lib.combine'"]);

    // KT_BINARY_EXPR (`a + b`)
    let binary_titles = quick_fix_titles(db.db(), file, &k_ref(text, "+", "plus"));
    assert_eq!(binary_titles, vec!["Import 'lib.plus'"]);

    // KT_INDEX_EXPR (`a[b]`)
    let index_titles = quick_fix_titles(db.db(), file, &k_ref(text, "a[b]", "get"));
    assert_eq!(index_titles, vec!["Import 'lib.get'"]);

    // KT_UNARY_EXPR (`-a`): hits `KT_UNARY_EXPR` in `use_shape` without panicking
    let unary_titles = quick_fix_titles(db.db(), file, &k_ref(text, "-a", "unaryMinus"));
    assert!(unary_titles.is_empty());
}

#[test]
fn kotlin_unresolved_reference_callable_ref_bare_and_bound() {
    let mut db = TestDb::new();
    db.add_kotlin(concat!(
        "package lib\n",
        "class Host\n",
        "fun targetFn() {}\n",
        "fun Host.extFn() {}\n",
    ));
    let text = concat!(
        "import lib.Host\n",
        "fun f(r: Host) {\n",
        "    val a = ::targetFn\n",
        "    val b = r::extFn\n",
        "}\n",
    );
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();

    let bare_titles = quick_fix_titles(db.db(), file, &k_ref(text, "targetFn", "targetFn"));
    assert_eq!(bare_titles, vec!["Import 'lib.targetFn'"]);

    let bound_titles = quick_fix_titles(db.db(), file, &k_ref(text, "extFn", "extFn"));
    assert_eq!(bound_titles, vec!["Import 'lib.extFn'"]);
}

#[test]
fn kotlin_unresolved_reference_super_receiver_offers_no_candidates() {
    let mut db = TestDb::new();
    db.add_kotlin(concat!(
        "package lib\n",
        "open class Base\n",
        "fun Base.extFn() {}\n",
    ));
    let text = concat!(
        "import lib.Base\n",
        "class Sub : Base() {\n",
        "    fun f() {\n",
        "        super.extFn()\n",
        "    }\n",
        "}\n",
    );
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();

    let titles = quick_fix_titles(db.db(), file, &k_ref(text, "extFn", "extFn"));
    assert!(
        titles.is_empty(),
        "super receiver must not offer extension candidates: {titles:?}"
    );
}

#[test]
fn kotlin_unresolved_reference_on_receiver_itself_stays_bare() {
    let mut db = TestDb::new();
    db.add_kotlin("package lib\nclass Box { fun ping() {} }\nval missing: Box = Box()\n");
    let text = "fun f() {\n    missing.ping()\n}\n";
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();

    let titles = quick_fix_titles(db.db(), file, &k_ref(text, "missing", "missing"));
    assert_eq!(titles, vec!["Import 'lib.missing'"]);
}

#[test]
fn kotlin_unresolved_reference_nested_call_expr() {
    let mut db = TestDb::new();
    db.add_kotlin("package lib\nfun maker(): () -> Unit = {}\n");
    let text = "fun f() {\n    maker()()\n}\n";
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();

    let titles = quick_fix_titles(db.db(), file, &k_ref(text, "maker()", "maker"));
    assert_eq!(titles, vec!["Import 'lib.maker'"]);
}

#[test]
fn kotlin_unresolved_reference_type_name_and_error_receiver_offer_no_extensions() {
    let mut db = TestDb::new();
    db.add_kotlin(concat!(
        "package lib\n",
        "class SomeType\n",
        "fun SomeType.extFn() {}\n",
    ));
    let text = concat!(
        "import lib.SomeType\n",
        "fun f() {\n",
        "    SomeType.extFn()\n",
        "    unknownVal.extFn()\n",
        "}\n",
    );
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();

    let type_recv = text.find("SomeType.extFn()").unwrap() + "SomeType.".len();
    let type_diag = Diagnostic::with_args(
        DiagnosticKind::KUnresolvedReference,
        TextRange::at(TextSize::from(type_recv as u32), TextSize::of("extFn")),
        [SmolStr::new("extFn")],
    );
    assert!(
        quick_fix_titles(db.db(), file, &type_diag).is_empty(),
        "type-name receiver must not offer extension candidates"
    );

    let err_recv = text.find("unknownVal.extFn()").unwrap() + "unknownVal.".len();
    let err_diag = Diagnostic::with_args(
        DiagnosticKind::KUnresolvedReference,
        TextRange::at(TextSize::from(err_recv as u32), TextSize::of("extFn")),
        [SmolStr::new("extFn")],
    );
    assert!(
        quick_fix_titles(db.db(), file, &err_diag).is_empty(),
        "error-type receiver must not offer extension candidates"
    );
}

#[test]
fn member_type_inside_own_package_class_is_importable() {
    let mut db = TestDb::new();
    db.add_java("package p;\npublic class Outer {\n    public static class Inner {}\n}\n");
    let java_text = "package p;\nclass User { Inner x; }\n";
    let (java_file, _) = db.add_java(java_text);

    db.add_kotlin("package p\nclass KOuter {\n    class KInner\n}\n");
    let kt_text = "package p\nclass KUser(val x: KInner)\n";
    let (kt_file, _) = db.add_kotlin(kt_text);
    db.seal_workspace();

    let j_diag = Diagnostic::with_args(
        DiagnosticKind::UnresolvedTypeRef,
        range_of(java_text, "Inner"),
        [SmolStr::new("Inner")],
    );
    assert_eq!(
        quick_fix_titles(db.db(), java_file, &j_diag),
        vec!["Import 'p.Outer.Inner'"]
    );

    let k_diag = Diagnostic::with_args(
        DiagnosticKind::KUnresolvedTypeRef,
        range_of(kt_text, "KInner"),
        [SmolStr::new("KInner")],
    );
    assert_eq!(
        quick_fix_titles(db.db(), kt_file, &k_diag),
        vec!["Import 'p.KOuter.KInner'"]
    );
}
