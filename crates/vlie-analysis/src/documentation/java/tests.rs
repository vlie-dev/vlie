// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::sync::Arc;

use vlie_common::{DiagnosticKind, Language};
use vlie_hir::CstPtr;
use vlie_salsa::{ClasspathCompleteness, SourceFile, TestDb};

use super::{JavaDocTarget, doc_reference_targets};

/// What each reference of `file` names, by its text, in source order.
fn named(db: &TestDb, file: SourceFile) -> Vec<(String, &'static str)> {
    let content = file.content(db.db()).clone();
    let targets = doc_reference_targets(db.db(), file);
    let mut found: Vec<_> = targets.iter().collect();
    found.sort_by_key(|r| r.range.start());
    found
        .into_iter()
        .map(|r| {
            let what = match r.target {
                JavaDocTarget::Member { .. } => "member",
                JavaDocTarget::Type(_) => "type",
                JavaDocTarget::TypeVariable { .. } => "variable",
                JavaDocTarget::Local { .. } => "local",
                JavaDocTarget::Unresolved => "unresolved",
                JavaDocTarget::NotInScope => "not in scope",
                JavaDocTarget::Unknown => "unknown",
                _ => "other",
            };
            (content[r.range].to_owned(), what)
        })
        .collect()
}

#[test]
fn bounds_that_run_in_a_cycle_name_nothing() {
    let (mut db, file) = TestDb::single_java(
        "interface A {\n  /** {@link #g(T)} {@link T#f} {@link T} */\n  <T extends U, U extends T> void g(T t);\n}",
    );
    db.seal_workspace();
    assert_eq!(
        named(&db, file),
        [
            ("#g(T)".to_owned(), "member"),
            ("T#f".to_owned(), "unknown"),
            ("T".to_owned(), "variable"),
        ]
    );
}

/// A class path that isn't whole could hold a name nothing in scope has, and
/// never a member a resolved class lacks.
#[test]
fn an_incomplete_classpath_hides_only_what_it_could_hold() {
    let source =
        "interface A {\n  /** {@link Missing} {@link gone.B#c} {@link A#nope} */\n  int X = 1;\n}";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let options = vlie_salsa::JavacOptions::parse(&["-Xdoclint:reference".to_string()]);
    let compiler = vlie_salsa::CompilerOptions::new(
        db.db_mut(),
        Default::default(),
        Default::default(),
        Arc::new(options),
        Default::default(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(compiler);
    let reported = |db: &TestDb| -> Vec<String> {
        crate::all_diagnostics(db.db(), file)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::UnresolvedDocReference)
            .map(|d| source[d.range].to_owned())
            .collect()
    };
    assert_eq!(reported(&db), ["Missing", "gone.B#c", "A#nope"]);
    let incomplete = BTreeSet::from([file.file_id(db.db())]);
    let completeness = ClasspathCompleteness::new(db.db_mut(), incomplete);
    db.db_mut().set_classpath_completeness(completeness);
    assert_eq!(reported(&db), ["A#nope"]);
}

#[test]
fn targets_follow_edits_of_declarations_imports_and_other_files() {
    let mut db = TestDb::new();
    let (other, _) = db.add_file_at(
        "p/B.java",
        "package p; public interface B { void f(int a); }",
        Language::Java,
    );
    let use_site = "import p.B;\ninterface A {\n  /** {@link B#f(int)} {@link #own} */\n  int X = 1;\n  void own();\n}";
    let (file, _) = db.add_file_at("A.java", use_site, Language::Java);
    db.seal_workspace();
    let spelled = |db: &TestDb| -> Vec<&'static str> {
        named(db, file).into_iter().map(|(_, what)| what).collect()
    };
    assert_eq!(spelled(&db), ["member", "member"]);

    db.set_file_text(
        other,
        "package p; public interface B { void f(long a, long b); }",
    );
    assert_eq!(spelled(&db), ["unresolved", "member"]);

    db.set_file_text(file, &use_site.replace("void own();", "void mine();"));
    assert_eq!(spelled(&db), ["unresolved", "unresolved"]);

    db.set_file_text(file, &use_site.replace("import p.B;", ""));
    assert_eq!(spelled(&db), ["not in scope", "member"]);
}

#[test]
fn a_comment_is_keyed_by_its_declaration() {
    let source = "interface A {\n  /// [#b]\n  int a = 1;\n  int b = 2;\n}";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let root = vlie_parser::queries::full_cst(db.db(), file).cst();
    let field = root
        .descendants()
        .find(|n| n.kind() == vlie_common::SyntaxKind::FIELD_DECL)
        .expect("a field");
    let targets = doc_reference_targets(db.db(), file);
    let of = targets.of(&CstPtr::from_node(&field, rowan::TextSize::default()));
    assert_eq!(of.len(), 1);
    assert_eq!(&source[of[0].range], "#b");
}
