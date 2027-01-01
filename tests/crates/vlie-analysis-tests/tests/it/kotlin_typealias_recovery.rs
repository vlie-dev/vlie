// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write;
use vlie_salsa::{Language, TestDb};

/// Recovery contract: an oversized or 2^30-shared typealias expansion used
/// across files produces no spurious inference or unresolved-type
/// diagnostics and terminates within bounded resources.
#[test]
fn oversized_and_exponential_typealiases_emit_no_spurious_diagnostics() {
    let mut defs = String::from("package defs\nclass Pair<A, B>\n");
    defs.push_str("typealias A0 = Int\n");
    for i in 1..=30 {
        let _ = writeln!(defs, "typealias A{i} = Pair<A{}, A{}>", i - 1, i - 1);
    }
    defs.push_str("typealias C0 = Int\n");
    for i in 1..=70 {
        let _ = writeln!(defs, "typealias C{i} = C{}", i - 1);
    }
    defs.push_str("typealias B1<T, U> = Pair<T, U>\n");
    for i in 2..=16 {
        let _ = writeln!(
            defs,
            "typealias B{i}<T, U> = B{}<B{}<T, U>, B{}<U, T>>",
            i - 1,
            i - 1,
            i - 1
        );
    }
    defs.push_str("typealias Asym = B16<Int, String>\n");

    let use_src = r#"package usepkg
import defs.A30
import defs.C70
import defs.Asym

fun acceptOversized(a: A30, c: C70, b: Asym): C70 {
    val copyA = a
    val copyB = b
    val copyC = c
    return copyC
}
"#;

    let mut db = TestDb::new();
    db.add_file_at("defs/Defs.kt", &defs, Language::Kotlin);
    let (use_sf, _) = db.add_file_at("usepkg/Use.kt", use_src, Language::Kotlin);
    db.seal_workspace();

    let diags = vlie_analysis::all_diagnostics(db.db(), use_sf);
    assert!(
        diags.is_empty(),
        "expected zero spurious diagnostics over bounded alias recovery, got: {diags:#?}"
    );
}

/// Deeply nested use-site applications of a generic duplicating alias
/// (`Twice<Twice<...>>`) share a per-resolution expansion guard in
/// `vlie-inference-bodies`, terminate in bounded time without panicking, and emit no
/// spurious diagnostics.
#[test]
fn nested_use_site_typealias_application_is_bounded() {
    let mut ty = String::from("Int");
    for _ in 0..20 {
        ty = format!("Twice<{ty}>");
    }
    let src = format!(
        "package p\nclass Pair<A, B>\ntypealias Twice<T> = Pair<T, T>\n\
             fun accept(x: {ty}): Any? {{ return x }}\n"
    );
    let start = std::time::Instant::now();
    let mut db = TestDb::new();
    let (sf, _) = db.add_file_at("p/NestedUse.kt", &src, Language::Kotlin);
    db.seal_workspace();

    let diags = vlie_analysis::all_diagnostics(db.db(), sf);
    assert!(
        diags.is_empty(),
        "expected zero spurious diagnostics on bounded use-site alias nesting, got: {diags:#?}"
    );
    assert!(
        start.elapsed().as_secs() < 10,
        "nested use-site alias application took too long: {:?}",
        start.elapsed()
    );
}
