// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Real-diagnostic and apply-and-reanalyze tests for Kotlin callable,
//! extension, and typealias `AddImport` quickfix code actions (`REQ-8411`, `REQ-9807`).

use std::path::PathBuf;

use salsa::Setter;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_salsa::{AvailabilityLevel, SourceFile};
use vlie_test_mocks::TestDb;

use vlie_ide_code_actions::code_actions::{CodeAction, CodeActionKind, compute_code_action};
use vlie_ide_edit::formatting::{FormatOptions, ImportLayout};
use vlie_ide_edit::transaction::apply;

fn fixture_archive(name: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures")
        .join(name)
}

fn diagnostics(db: &TestDb, file: SourceFile) -> Vec<Diagnostic> {
    let report =
        vlie_analysis::compute_file_diagnostics(db.db(), file, AvailabilityLevel::FullSemantic);
    assert!(!report.partial, "diagnostic pipeline returned partial");
    report.diagnostics.to_vec()
}

fn error_diagnostics(db: &TestDb, file: SourceFile) -> Vec<Diagnostic> {
    let file_id = file.file_id(db.db());
    diagnostics(db, file)
        .into_iter()
        .filter(|d| vlie_salsa::diagnostic_level(db.db(), file_id, d.kind) == Severity::Error)
        .collect()
}

fn diagnostic_code_actions(db: &TestDb, file: SourceFile, shown: &[Diagnostic]) -> Vec<CodeAction> {
    vlie_ide_code_actions::code_actions::code_actions(
        db.db(),
        file,
        None,
        shown,
        shown,
        &|kind| kind == CodeActionKind::QuickFix,
        &ImportLayout::default,
    )
}

fn fix_all_action(db: &TestDb, file: SourceFile, shown: &[Diagnostic]) -> Option<CodeAction> {
    vlie_ide_code_actions::code_actions::code_actions(
        db.db(),
        file,
        None,
        &[],
        shown,
        &|kind| kind == CodeActionKind::FixAll,
        &ImportLayout::default,
    )
    .into_iter()
    .next()
}

fn find_diagnostic<'a>(
    diags: &'a [Diagnostic],
    text: &str,
    kind: DiagnosticKind,
    snippet: &str,
    name: &str,
) -> &'a Diagnostic {
    let base = text.find(snippet).expect(snippet);
    let end = base + snippet.len();
    diags
        .iter()
        .find(|d| {
            let d_start = usize::from(d.range.start());
            let d_end = usize::from(d.range.end());
            d.kind == kind
                && d_start >= base
                && d_end <= end
                && d.args.first().map(|s| s.as_str()) == Some(name)
        })
        .unwrap_or_else(|| panic!("expected {kind:?} for '{name}' in '{snippet}'; got {diags:?}"))
}

fn apply_and_reanalyze(db: &mut TestDb, file: SourceFile, action: &CodeAction) -> String {
    let before = file.content(db.db()).to_string();
    let tx = compute_code_action(db.db(), file, &action.data, &FormatOptions::default())
        .expect("compute_code_action should succeed");
    assert_eq!(tx.file_edits.len(), 1);
    let after = apply(&before, &tx.file_edits[0].edits);
    file.set_text(db.db_mut())
        .to(vlie_salsa::SourceText::from(after.as_str()));
    after
}

/// REQ-8411: `K06004` on `launch {}` offers `Import 'kotlinx.coroutines.launch'`
/// from a fixture archive, rejects the incompatible `lib.calls.launch(Int)`,
/// and removes the diagnostic on reanalysis.
#[test]
fn archive_launch_offers_kotlinx_coroutines_launch_and_repairs_cleanly() {
    let text = "\
package q

fun main() {
    launch {}
}
";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    vlie_ide_tests::test_fixtures::use_archives(
        &mut db,
        [
            "stdlib-slice.jar",
            "kotlin-callables.jar",
            "kotlin-import-fixes.jar",
        ]
        .map(fixture_archive),
    );

    let diags = error_diagnostics(&db, file);
    let d = find_diagnostic(
        &diags,
        text,
        DiagnosticKind::KUnresolvedReference,
        "launch {}",
        "launch",
    );
    let actions = diagnostic_code_actions(&db, file, std::slice::from_ref(d));
    let titles: Vec<&str> = actions.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(titles, ["Import 'kotlinx.coroutines.launch'"]);

    let after = apply_and_reanalyze(&mut db, file, &actions[0]);
    assert!(
        after.contains("import kotlinx.coroutines.launch"),
        "{after}"
    );
    assert_eq!(error_diagnostics(&db, file), [], "{after}");
}

/// REQ-8411: `K06004` on `list.toList()` offers the archive extension only
/// when the receiver matches `Iterable<T>` (and not for `Int`), and repairs
/// cleanly on reanalysis.
#[test]
fn archive_to_list_offers_extension_only_on_matching_receiver_and_repairs() {
    let text = "\
package q

fun ok(list: List<Int>): List<Int> = list.toList()
";
    let mismatch = "\
package q

fun bad(n: Int) {
    n.toList()
}
";
    let mut db = TestDb::new();
    // Minimal `kotlin.collections` hierarchy without default-imported `toList`,
    // so `list.toList()` produces a real `K06004` repaired by `lib.ext.toList`.
    db.add_kotlin(
        "\
package kotlin.collections

interface Iterable<out T>
interface List<out T> : Iterable<T>
",
    );
    let (ok_file, _) = db.add_kotlin(text);
    let (bad_file, _) = db.add_kotlin(mismatch);
    db.seal_workspace();
    vlie_ide_tests::test_fixtures::use_archives(
        &mut db,
        [fixture_archive("kotlin-import-fixes.jar")],
    );

    let ok_diags = error_diagnostics(&db, ok_file);
    let d = find_diagnostic(
        &ok_diags,
        text,
        DiagnosticKind::KUnresolvedReference,
        "list.toList()",
        "toList",
    );
    let actions = diagnostic_code_actions(&db, ok_file, std::slice::from_ref(d));
    let titles: Vec<&str> = actions.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(titles, ["Import 'lib.ext.toList'"]);

    let after = apply_and_reanalyze(&mut db, ok_file, &actions[0]);
    assert!(after.contains("import lib.ext.toList"), "{after}");
    assert_eq!(error_diagnostics(&db, ok_file), [], "{after}");

    let bad_diags = error_diagnostics(&db, bad_file);
    let bad_d = find_diagnostic(
        &bad_diags,
        mismatch,
        DiagnosticKind::KUnresolvedReference,
        "n.toList()",
        "toList",
    );
    assert!(diagnostic_code_actions(&db, bad_file, std::slice::from_ref(bad_d)).is_empty());
}

/// REQ-8411: archive extensions filter by receiver class, generic arguments,
/// nullability, and use-site shape (property vs call), and each offered fix
/// repairs its real diagnostic on reanalysis.
#[test]
fn archive_extensions_and_properties_filter_by_receiver_and_use_shape() {
    let cases = [
        (
            "fun f(list: List<Int>): Int = list.second()",
            "list.second()",
            "second",
            "Import 'lib.calls.second'",
        ),
        (
            "fun f(strings: List<String>): String = strings.joined()",
            "strings.joined()",
            "joined",
            "Import 'lib.calls.joined'",
        ),
        (
            "fun f(text: String): String = text.shout()",
            "text.shout()",
            "shout",
            "Import 'lib.calls.shout'",
        ),
        (
            "fun f(nullable: String?): String? = nullable?.shout()",
            "nullable?.shout()",
            "shout",
            "Import 'lib.calls.shout'",
        ),
        (
            "fun f(nullable: String?): String = nullable.orDash()",
            "nullable.orDash()",
            "orDash",
            "Import 'lib.calls.orDash'",
        ),
        (
            "fun f(text: String): Char = text.head",
            "text.head",
            "head",
            "Import 'lib.calls.head'",
        ),
        (
            "fun f(): String = version",
            "version",
            "version",
            "Import 'lib.calls.version'",
        ),
        (
            "fun f(): Int = launch(1)",
            "launch(1)",
            "launch",
            "Import 'lib.calls.launch'",
        ),
    ];

    for (body, snippet, name, expected_title) in cases {
        let text = format!("package q\n\n{body}\n");
        let mut db = TestDb::new();
        let (file, _) = db.add_kotlin(&text);
        db.seal_workspace();
        vlie_ide_tests::test_fixtures::use_archives(
            &mut db,
            [
                "stdlib-slice.jar",
                "kotlin-callables.jar",
                "kotlin-import-fixes.jar",
            ]
            .map(fixture_archive),
        );

        let diags = error_diagnostics(&db, file);
        let d = find_diagnostic(
            &diags,
            &text,
            DiagnosticKind::KUnresolvedReference,
            snippet,
            name,
        );
        let actions = diagnostic_code_actions(&db, file, std::slice::from_ref(d));
        let titles: Vec<&str> = actions.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(
            titles,
            [expected_title],
            "{body} (diag={d:?}, slice={:?})",
            &text[usize::from(d.range.start())..usize::from(d.range.end())]
        );

        let after = apply_and_reanalyze(&mut db, file, &actions[0]);
        assert_eq!(error_diagnostics(&db, file), [], "{body}\n{after}");
    }

    // Negative cases: mismatching receiver, generic arg mismatch, nullability
    // mismatch, non-invokable property called as function, function read as value.
    let rejected = [
        ("fun f(n: Int) { n.second() }", "n.second()", "second"),
        (
            "fun f(ints: List<Int>) { ints.joined() }",
            "ints.joined()",
            "joined",
        ),
        (
            "fun f(nullable: String?) { nullable.shout() }",
            "nullable.shout()",
            "shout",
        ),
        ("fun f(n: Int) { n.head }", "n.head", "head"),
        ("fun f(text: String) { text.head() }", "text.head()", "head"),
        (
            "fun f(text: String) { val x = text.shout }",
            "text.shout",
            "shout",
        ),
        ("fun f() { version() }", "version()", "version"),
        ("fun f() { val x = launch }", "launch", "launch"),
    ];

    for (body, snippet, name) in rejected {
        let text = format!("package q\n\n{body}\n");
        let mut db = TestDb::new();
        let (file, _) = db.add_kotlin(&text);
        db.seal_workspace();
        vlie_ide_tests::test_fixtures::use_archives(
            &mut db,
            [
                "stdlib-slice.jar",
                "kotlin-callables.jar",
                "kotlin-import-fixes.jar",
            ]
            .map(fixture_archive),
        );

        let diags = error_diagnostics(&db, file);
        let d = find_diagnostic(
            &diags,
            &text,
            DiagnosticKind::KUnresolvedReference,
            snippet,
            name,
        );
        let actions = diagnostic_code_actions(&db, file, std::slice::from_ref(d));
        assert!(actions.is_empty(), "{body}: unexpected {actions:?}");
    }
}

/// REQ-8411: implicit receivers follow `vlie-inference-bodies` rules — a plain nested
/// class does not have an outer instance receiver, an `inner` class does,
/// and generic enclosing classes preserve their type parameters.
#[test]
fn implicit_receivers_respect_nested_vs_inner_and_generic_class_args() {
    // 1. Nested vs inner class: only `inner class` has an `Outer` receiver.
    let nested_text = "\
package q

class Outer {
    class Nested {
        fun f() {
            outerExt()
        }
    }
}
";
    let inner_text = "\
package q

class Outer {
    inner class Inner {
        fun f() {
            outerExt()
        }
    }
}
";
    let outer_ext = "\
package p

import q.Outer

fun Outer.outerExt() {}
";
    {
        let mut db = TestDb::new();
        db.add_kotlin(outer_ext);
        let (file, _) = db.add_kotlin(nested_text);
        db.seal_workspace();
        let diags = error_diagnostics(&db, file);
        let d = find_diagnostic(
            &diags,
            nested_text,
            DiagnosticKind::KUnresolvedReference,
            "outerExt()",
            "outerExt",
        );
        assert!(
            diagnostic_code_actions(&db, file, std::slice::from_ref(d)).is_empty(),
            "plain nested class must not receive outer class extensions"
        );
    }
    {
        let mut db = TestDb::new();
        db.add_kotlin(outer_ext);
        let (file, _) = db.add_kotlin(inner_text);
        db.seal_workspace();
        let diags = error_diagnostics(&db, file);
        let d = find_diagnostic(
            &diags,
            inner_text,
            DiagnosticKind::KUnresolvedReference,
            "outerExt()",
            "outerExt",
        );
        let actions = diagnostic_code_actions(&db, file, std::slice::from_ref(d));
        let titles: Vec<&str> = actions.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(titles, ["Import 'p.outerExt'"]);
        let after = apply_and_reanalyze(&mut db, file, &actions[0]);
        assert_eq!(error_diagnostics(&db, file), [], "{after}");
    }

    // 2. Generic enclosing class `Holder<T>` preserves `T` (not star-projected),
    // so `Holder<T>.anyHolder()` is offered while `Holder<Box>.boxHolder()` is not.
    let generic_ok = "\
package q

class Holder<T> {
    fun f() {
        anyHolder()
    }
}
";
    let generic_bad = "\
package q

class Holder<T> {
    fun f() {
        boxHolder()
    }
}
";
    let generic_ext = "\
package p

import q.Holder

class Box
fun <T> Holder<T>.anyHolder() {}
fun Holder<Box>.boxHolder() {}
";
    {
        let mut db = TestDb::new();
        db.add_kotlin(generic_ext);
        let (file, _) = db.add_kotlin(generic_ok);
        db.seal_workspace();
        let diags = error_diagnostics(&db, file);
        let d = find_diagnostic(
            &diags,
            generic_ok,
            DiagnosticKind::KUnresolvedReference,
            "anyHolder()",
            "anyHolder",
        );
        let actions = diagnostic_code_actions(&db, file, std::slice::from_ref(d));
        let titles: Vec<&str> = actions.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(titles, ["Import 'p.anyHolder'"]);
        let after = apply_and_reanalyze(&mut db, file, &actions[0]);
        assert_eq!(error_diagnostics(&db, file), [], "{after}");
    }
    {
        let mut db = TestDb::new();
        db.add_kotlin(generic_ext);
        let (file, _) = db.add_kotlin(generic_bad);
        db.seal_workspace();
        let diags = error_diagnostics(&db, file);
        let d = find_diagnostic(
            &diags,
            generic_bad,
            DiagnosticKind::KUnresolvedReference,
            "boxHolder()",
            "boxHolder",
        );
        assert!(
            diagnostic_code_actions(&db, file, std::slice::from_ref(d)).is_empty(),
            "generic Holder<T> must not match Holder<Box> extension"
        );
    }
}

/// REQ-8411: `K06001` in type position offers no functions or properties, and
/// imports workspace lowercase typealiases and library typealiases cleanly.
#[test]
fn k06001_offers_typealiases_and_no_functions_with_reanalysis() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "\
package p

class Box
typealias myAlias = Box
fun helper() {}
",
    );
    let bad_text = "\
package q

val badFn: helper = null!!
val badArchiveFn: launch = null!!
val badArchiveProp: version = null!!
";
    let good_text = "\
package q

import p.Box

val x: myAlias = Box()
";
    let lib_alias_text = "\
package q

fun f(names: Names): Int = names.size
";
    let (bad_file, _) = db.add_kotlin(bad_text);
    let (good_file, _) = db.add_kotlin(good_text);
    let (lib_alias_file, _) = db.add_kotlin(lib_alias_text);
    db.seal_workspace();
    vlie_ide_tests::test_fixtures::use_archives(
        &mut db,
        [
            "stdlib-slice.jar",
            "kotlin-callables.jar",
            "kotlin-import-fixes.jar",
        ]
        .map(fixture_archive),
    );

    let bad_diags = error_diagnostics(&db, bad_file);
    for (snippet, name) in [
        ("val badFn: helper", "helper"),
        ("val badArchiveFn: launch", "launch"),
        ("val badArchiveProp: version", "version"),
    ] {
        let d = find_diagnostic(
            &bad_diags,
            bad_text,
            DiagnosticKind::KUnresolvedTypeRef,
            snippet,
            name,
        );
        assert!(
            diagnostic_code_actions(&db, bad_file, std::slice::from_ref(d)).is_empty(),
            "K06001 must not offer callable '{name}'"
        );
    }

    let good_diags = error_diagnostics(&db, good_file);
    let d = find_diagnostic(
        &good_diags,
        good_text,
        DiagnosticKind::KUnresolvedTypeRef,
        "val x: myAlias",
        "myAlias",
    );
    let actions = diagnostic_code_actions(&db, good_file, std::slice::from_ref(d));
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Import 'p.myAlias'");
    let after = apply_and_reanalyze(&mut db, good_file, &actions[0]);
    assert!(after.contains("import p.myAlias"), "{after}");
    assert_eq!(error_diagnostics(&db, good_file), [], "{after}");

    let lib_diags = error_diagnostics(&db, lib_alias_file);
    let d = find_diagnostic(
        &lib_diags,
        lib_alias_text,
        DiagnosticKind::KUnresolvedTypeRef,
        "names: Names",
        "Names",
    );
    let actions = diagnostic_code_actions(&db, lib_alias_file, std::slice::from_ref(d));
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Import 'lib.calls.Names'");
    let after = apply_and_reanalyze(&mut db, lib_alias_file, &actions[0]);
    assert!(after.contains("import lib.calls.Names"), "{after}");
    assert_eq!(error_diagnostics(&db, lib_alias_file), [], "{after}");
}

/// A clashing single import falls back to `Qualify as` for a top-level
/// function (repairing `K06004` on reanalysis), and omits an extension.
#[test]
fn callable_clash_qualifies_top_level_and_omits_extension_with_reanalysis() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "\
package p

class Box
fun helper() {}
fun Box.shout(): Box = this
",
    );
    let text = "\
package q

import other.helper
import other.shout
import p.Box

fun use(b: Box) {
    helper()
    b.shout()
}
";
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();

    let diags = error_diagnostics(&db, file);
    let helper_d = find_diagnostic(
        &diags,
        text,
        DiagnosticKind::KUnresolvedReference,
        "helper()",
        "helper",
    );
    let shout_d = find_diagnostic(
        &diags,
        text,
        DiagnosticKind::KUnresolvedReference,
        "b.shout()",
        "shout",
    );
    assert!(diagnostic_code_actions(&db, file, std::slice::from_ref(shout_d)).is_empty());

    let actions = diagnostic_code_actions(&db, file, std::slice::from_ref(helper_d));
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].title, "Qualify as 'p.helper'");
    let after = apply_and_reanalyze(&mut db, file, &actions[0]);
    assert!(after.contains("p.helper()"), "{after}");
    let remaining: Vec<_> = error_diagnostics(&db, file)
        .into_iter()
        .filter(|d| d.kind == DiagnosticKind::KUnresolvedReference)
        .map(|d| d.args[0].clone())
        .collect();
    // `helper()` is resolved; only `b.shout()` remains unresolved.
    assert_eq!(remaining, ["shout"], "{after}");
}

/// REQ-9932, REQ-8411: `FixAll` combines a bare function, a lowercase
/// typealias, and a matching-receiver extension in one transaction while
/// leaving the same extension name on a mismatching receiver untouched.
#[test]
fn fix_all_mixed_batch_repairs_matching_sites_and_leaves_mismatch() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "\
package p

class Box
class Other
typealias myAlias = Box
fun helper() {}
fun Box.shout(): Box = this
",
    );
    let text = "\
package q

import p.Box
import p.Other

fun use(b: Box, o: Other): myAlias {
    helper()
    b.shout()
    o.shout()
    return b
}
";
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();

    let shown = error_diagnostics(&db, file);
    let action = fix_all_action(&db, file, &shown).expect("FixAll should be offered");
    let after = apply_and_reanalyze(&mut db, file, &action);
    assert!(after.contains("import p.helper"), "{after}");
    assert!(after.contains("import p.myAlias"), "{after}");
    assert!(after.contains("import p.shout"), "{after}");

    // Only `o.shout()` remains unresolved (now as wrong receiver because
    // `import p.shout` brings `Box.shout` into scope); `helper()`, `myAlias`,
    // and `b.shout()` are clean, and a second `FixAll` offers nothing more.
    let remaining = error_diagnostics(&db, file);
    assert_eq!(remaining.len(), 1, "{remaining:?}\n{after}");
    assert_eq!(
        remaining[0].kind,
        DiagnosticKind::KUnresolvedReferenceWrongReceiver
    );
    assert_eq!(remaining[0].args.as_ref(), ["shout"]);
    let mismatch_at = after.find("o.shout()").unwrap();
    assert_eq!(usize::from(remaining[0].range.start()), mismatch_at);
    assert!(fix_all_action(&db, file, &remaining).is_none());
}

/// REQ-9807: a Kotlin file imports a declaration of the unnamed package by
/// its simple name, one at a time and with `FixAll`.
#[test]
fn a_declaration_of_the_unnamed_package_is_imported_in_kotlin() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "\
class Root
typealias Alias = Root
fun act() {}
val item = 1
fun Root.extend() {}
",
    );
    let text = "\
package q

fun use(root: Root, alias: Alias) {
    act()
    root.extend()
    val copy = item
}
";
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();

    let shown = error_diagnostics(&db, file);
    let titles: Vec<String> = diagnostic_code_actions(&db, file, &shown)
        .into_iter()
        .map(|action| action.title)
        .collect();
    for name in ["Root", "Alias", "act", "item"] {
        let title = format!("Import '{name}'");
        assert!(titles.contains(&title), "{title}: {titles:?}");
    }

    let action = fix_all_action(&db, file, &shown).expect("FixAll should be offered");
    let mut after = apply_and_reanalyze(&mut db, file, &action);
    // The extension's receiver has a type only once `Root` is imported.
    let left = error_diagnostics(&db, file);
    if let Some(action) = fix_all_action(&db, file, &left) {
        after = apply_and_reanalyze(&mut db, file, &action);
    }
    assert!(after.contains("import extend\n"), "{after}");
    assert_eq!(error_diagnostics(&db, file), [], "{after}");
}

/// JLS 7.5.1: no Java import names a type of the unnamed package or a member
/// of one, so neither the fixes nor organizing the imports write one.
#[test]
fn a_type_of_the_unnamed_package_is_not_imported_in_java() {
    let mut db = TestDb::new();
    db.add_java("public class Root { public static class Inner {} }");
    let text = "package q;\n\nclass A { Root root; Inner inner; }\n";
    let (file, _) = db.add_java(text);
    db.seal_workspace();

    let shown = error_diagnostics(&db, file);
    assert_eq!(shown.len(), 2, "{shown:?}");
    let actions = vlie_ide_code_actions::code_actions::code_actions(
        db.db(),
        file,
        None,
        &shown,
        &shown,
        &|_| true,
        &ImportLayout::default,
    );
    for action in actions {
        let fix = compute_code_action(db.db(), file, &action.data, &FormatOptions::default());
        for edit in fix.iter().flat_map(|tx| tx.file_edits.iter()) {
            let after = apply(text, &edit.edits);
            assert!(!after.contains("import"), "{}: {after}", action.title);
        }
    }
}
