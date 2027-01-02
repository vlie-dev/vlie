// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where the references of a Javadoc comment stand, which declaration each
//! comment belongs to, and where a reference leads in the editor.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_analysis_documentation::documentation::java::{
    JavaDocTarget, doc_reference_targets, set_memo_capacity,
};
use vlie_analysis_documentation::documentation::{
    DocTarget, java_reference_at, references, resolve_reference,
};
use vlie_core::Language;
use vlie_hir_queries::{CstPtr, DefKind};
use vlie_salsa::{SourceFile, TestDb};
use vlie_syntax_kind::SyntaxKind;

use crate::support::{comment_with, workspace};

/// The text of each reference of the comment of `source` that holds `marker`.
fn texts(source: &str, marker: &str) -> Vec<String> {
    let (db, file) = TestDb::single_java(source);
    let comment = comment_with(&db, file, marker);
    references(&comment, Language::Java)
        .into_iter()
        .map(|range| source[range].to_owned())
        .collect()
}

#[test]
fn each_tag_that_takes_a_reference_gives_it() {
    for (tag, expected) in [
        ("{@link A#b c}", &["A#b"] as &[&str]),
        ("{@linkplain A the a}", &["A"]),
        ("@see A#b()", &["A#b()"]),
        ("@see n/p.A", &["n/p.A"]),
        ("{@value #B}", &["#B"]),
        ("{@value %d #B}", &["#B"]),
        ("@throws Gone when", &["Gone"]),
        ("@exception Gone when", &["Gone"]),
        ("{@inheritDoc A}", &["A"]),
        ("@serialField name A the a", &["A"]),
        ("@provides A the a", &["A"]),
        ("@uses A the a", &["A"]),
        ("{@return the {@link A}}", &["A"]),
        ("@return the {@link A} or {@link B}", &["A", "B"]),
        ("@param b as {@link A}", &["A"]),
        ("<a title=\"{@link A}\">x</a>", &["A"]),
        // A tag with no reference, and one that holds text.
        ("{@value}", &[]),
        ("{@inheritDoc}", &[]),
        ("@param a the a", &[]),
        ("@return the a", &[]),
        ("@see \"A book\"", &[]),
        ("@see <a href=\"x\">A</a>", &[]),
        ("{@code {@link A}}", &[]),
        ("{@literal {@link A}}", &[]),
        ("@since A", &[]),
        ("A#b", &[]),
        ("[A]", &[]),
    ] {
        let source = format!("/**\n * {tag}\n */\nclass A {{}}");
        assert_eq!(texts(&source, "/**"), expected, "tag: {tag}");
    }
}

#[test]
fn a_malformed_reference_gives_nothing_and_leaves_the_next_intact() {
    for malformed in [
        "{@link foo)bar(int)}",
        "{@link #m(int}",
        "{@link }",
        "{@link #}",
        "{@link A.}",
        "{@link A#b#c}",
        "{@link /A}",
        "{@link 1}",
        "{@throws A#b}",
        "{@link #m(?)}",
    ] {
        let source = format!("/** {malformed} {{@link Next}} */\nclass A {{}}");
        assert_eq!(texts(&source, "/**"), ["Next"], "malformed: {malformed}");
    }
}

#[test]
fn a_range_counts_bytes_from_the_start_of_the_file() {
    let source = "// ünï\n/** 😀 é {@link Ä#ö(int, String)} 漢字\n\
                  * @see  Ä */\nclass Ä {}";
    let (db, file) = TestDb::single_java(source);
    let comment = comment_with(&db, file, "/**");
    let found = references(&comment, Language::Java);
    let at = |text: &str| {
        let start = source.find(text).unwrap();
        (start, start + text.len())
    };
    let found: Vec<(usize, usize)> = found
        .into_iter()
        .map(|r| (usize::from(r.start()), usize::from(r.end())))
        .collect();
    let second = source.find("@see  ").unwrap() + "@see  ".len();
    assert_eq!(
        found,
        [at("Ä#ö(int, String)"), (second, second + "Ä".len())]
    );
}

/// The block tags of a comment are read before the tags inside it, and the
/// ranges come in source order all the same.
#[test]
fn the_ranges_come_in_source_order() {
    let source = "/** {@link A} {@link B}\n * @see C\n * @throws D {@link E}\n */\nclass A {}";
    assert_eq!(texts(source, "/**"), ["A", "B", "C", "D", "E"]);
}

#[test]
fn a_run_of_markdown_lines_is_one_comment_of_its_first_line() {
    let source = "/// See [A] and [the b][A#b], not [web](https://x).\n\
                  /// Also {@link C} and [D][].\n\
                  class A { /** {@link E} */ int b; }";
    assert_eq!(texts(source, "[A]"), ["A", "A#b", "C", "D"]);
    assert!(
        texts(source, "Also").is_empty(),
        "a line in the run starts no comment"
    );
    // A label the comment defines a link for is no reference.
    let defined = "/// See [A] and [B].\n///\n/// [A]: https://example.com\nclass A {}";
    assert_eq!(texts(defined, "See"), ["B"]);
}

#[test]
fn a_token_that_starts_no_doc_comment_has_no_reference() {
    for comment in ["/* {@link A} */", "// {@link A}", "/**/", "/** {@link A}"] {
        let source = format!("{comment}\nclass A {{}}");
        assert!(texts(&source, "/").is_empty(), "comment: {comment}");
    }
}

/// The declarations of `source` of the kind `kind` with the references
/// their comments hold.
fn of_kind(source: &str, kind: SyntaxKind) -> Vec<Vec<&str>> {
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let targets = doc_reference_targets(db.db(), file);
    vlie_parse_queries::queries::full_cst(db.db(), file)
        .cst()
        .descendants()
        .filter(|n| n.kind() == kind)
        .map(|n| {
            targets
                .of(&CstPtr::from_node(&n, rowan::TextSize::default()))
                .iter()
                .map(|r| &source[r.range])
                .collect()
        })
        .collect()
}

#[test]
fn a_comment_belongs_to_the_declaration_that_follows_it() {
    use SyntaxKind::*;
    let source = "/** {@link a} */\nclass A {\n/** {@link b} */ int b, c;\n\
                  /** {@link d} */ void d() { /** {@link e} */ int e; }\n\
                  /** {@link f} */ A() {}\n\
                  /** {@link g} */ /** {@link h} */ @Deprecated static class G {}\n\
                  /** no reference */ int i;\n}\n\
                  /** {@link j} */ enum J { /** {@link k} */ K }\n\
                  /** {@link l} */ record L(int m) {}\n\
                  /** {@link n} */ interface N {}\n\
                  /** {@link o} */ @interface O {}\n";
    for (kind, expected) in [
        (CLASS_DECL, vec![vec!["a"], vec!["g", "h"]]),
        (FIELD_DECL, vec![vec!["b"], vec![]]),
        // The comment in a body belongs to the method around it.
        (METHOD_DECL, vec![vec!["d", "e"]]),
        (CONSTRUCTOR_DECL, vec![vec!["f"]]),
        (ENUM_DECL, vec![vec!["j"]]),
        (ENUM_CONSTANT, vec![vec!["k"]]),
        (RECORD_DECL, vec![vec!["l"]]),
        (INTERFACE_DECL, vec![vec!["n"]]),
        (ANNOTATION_DECL, vec![vec!["o"]]),
    ] {
        assert_eq!(of_kind(source, kind), expected, "{kind:?}");
    }
    let package = of_kind("/** {@link a} */ package p;", PACKAGE_DECL);
    assert_eq!(package, [["a"]]);
    let module = of_kind("/** {@link a} */ module m {}", MODULE_DECL);
    assert_eq!(module, [["a"]]);
}

#[test]
fn a_comment_with_no_declaration_or_no_end_gives_no_target() {
    for source in [
        "class A {}\n/** {@link A} */",
        "/** {@link A} */",
        "/** {@link A} */ import java.util.List;",
        "class A {}\n/** {@link A}",
        "class A {} /** none */",
    ] {
        let (mut db, file) = TestDb::single_java(source);
        db.seal_workspace();
        let targets = doc_reference_targets(db.db(), file);
        assert_eq!(targets.iter().count(), 0, "source: {source}");
    }
}

/// A comment before a declaration that isn't finished is still read from it.
#[test]
fn an_unfinished_declaration_still_has_its_references_resolved() {
    for source in [
        "class B {} /** {@link B} */ class",
        "class B {} /** {@link B} */ enum {",
        "class B { /** {@link B} */ int ; }",
        "class B { /** {@link B} */ void (",
        "class B {} /** {@link B} */ @interface",
    ] {
        let (mut db, file) = TestDb::single_java(source);
        db.seal_workspace();
        let targets = doc_reference_targets(db.db(), file);
        let found: Vec<_> = targets.iter().map(|r| &r.target).collect();
        assert!(matches!(found[..], [JavaDocTarget::Type(_)]), "{source}");
    }
}

#[test]
fn a_target_is_found_by_the_exact_range_of_its_reference() {
    let source = "/** {@link A#a} {@link Gone} */\nclass A { int a; }";
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    let targets = doc_reference_targets(db.db(), file);
    let found = references(&comment_with(&db, file, "/**"), Language::Java);
    assert!(matches!(
        targets.at(found[0]),
        Some(JavaDocTarget::Member { field: true, .. })
    ));
    assert_eq!(targets.at(found[1]), Some(&JavaDocTarget::NotInScope));
    let inner = rowan::TextRange::new(found[0].start(), found[0].end() - rowan::TextSize::from(1));
    assert_eq!(targets.at(inner), None);
}

/// Where the reference `reference` of `file` leads, in words.
fn destination(db: &TestDb, file: SourceFile, target: Option<DocTarget<'_>>) -> String {
    let member = |member: vlie_hir_queries::MemberId<'_>| {
        let class = member.owner.fqn(db.db()).class_path.join(".");
        format!("{class} {}", member.index)
    };
    match target {
        None => "nowhere".to_owned(),
        Some(DocTarget::Symbol(DefKind::Type(class))) => {
            format!("type {}", class.fqn(db.db()).class_path.join("."))
        }
        Some(DocTarget::Symbol(DefKind::Function(m))) => format!("function {}", member(m)),
        Some(DocTarget::Symbol(DefKind::Field(m))) => format!("field {}", member(m)),
        Some(DocTarget::Symbol(DefKind::Property(m))) => format!("property {}", member(m)),
        Some(DocTarget::Symbol(DefKind::Constructor(m))) => format!("constructor {}", member(m)),
        Some(DocTarget::Symbol(_)) => "another symbol".to_owned(),
        Some(DocTarget::Local(target)) => {
            assert_eq!(target.file, file.file_id(db.db()));
            assert_eq!(target.full_range, target.focus_range);
            format!("name {}", &file.content(db.db())[target.focus_range])
        }
    }
}

#[test]
fn a_reference_leads_to_the_declaration_it_names() {
    let source = "class A<T> {\n/** {@link A} {@link #f} {@link #m} {@link A#A(int)} {@link T}\n\
                  {@link java.lang} {@link int} {@link java.base} {@link Gone} {@link #gone}\n\
                  {@link gone/A} {@link A#A()} */\nint f;\nvoid m() {}\nA(int x) {}\n\n\
                  Object o = new A(1) { /** {@link #q} */ int q; };\n}";
    let (db, file) = workspace("A.java", source, &[]);
    let found: Vec<(&str, String)> = ["{@link A}", "{@link #q}"]
        .into_iter()
        .flat_map(|marker| references(&comment_with(&db, file, marker), Language::Java))
        .map(|range| {
            let target = java_reference_at(db.db(), file, range);
            (&source[range], destination(&db, file, target))
        })
        .collect();
    let expected = [
        ("A", "type A"),
        ("#f", "field A 0"),
        ("#m", "function A 1"),
        ("A#A(int)", "constructor A 2"),
        ("T", "nowhere"),
        ("java.lang", "nowhere"),
        ("int", "nowhere"),
        ("java.base", "nowhere"),
        ("Gone", "nowhere"),
        ("#gone", "nowhere"),
        ("gone/A", "nowhere"),
        ("A#A()", "nowhere"),
        ("#q", "name q"),
    ];
    let found: Vec<(&str, &str)> = found.iter().map(|(t, d)| (*t, d.as_str())).collect();
    assert_eq!(found, expected);
    let none = rowan::TextRange::new(0.into(), 5.into());
    assert!(java_reference_at(db.db(), file, none).is_none());
}

/// A Java file reads a Kotlin class through its JVM accessors, and the
/// reference leads to what the Kotlin source declares.
#[test]
fn a_kotlin_accessor_leads_to_its_property() {
    let mut db = TestDb::new();
    db.add_kotlin("package p\nclass K(val size: Int) { fun run() {} }");
    let source = "/** {@link p.K#getSize()} {@link p.K#run()} {@link p.K} {@link p.K#size()} */\n\
                  class A {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    let found: Vec<String> = references(&comment_with(&db, file, "/**"), Language::Java)
        .into_iter()
        .map(|range| destination(&db, file, java_reference_at(db.db(), file, range)))
        .map(|d| {
            d.trim_end_matches(|c: char| c.is_numeric() || c == ' ')
                .to_owned()
        })
        .collect();
    assert_eq!(found, ["property K", "function K", "type K", "nowhere"]);
}

#[test]
fn a_java_reference_is_looked_up_by_its_text_without_white_space() {
    let source = "class A { void m(int a, String b) {}\n\
                  /** {@link #m(int,\n String)} */ int x; /** {@link A} */ int y; }";
    let (db, file) = workspace("A.java", source, &[]);
    let comment = comment_with(&db, file, "#m");
    let resolve = |reference: &str| {
        let target = resolve_reference(db.db(), file, &comment, reference);
        destination(&db, file, target)
    };
    assert_eq!(resolve("#m(int,\n String)"), "function A 0");
    assert_eq!(resolve("#m( int, String )"), "function A 0");
    assert_eq!(resolve("#m"), "nowhere");
    // The other comment's reference isn't one of this comment.
    assert_eq!(resolve("A"), "nowhere");
}

/// How often `doc_reference_targets` ran while `query` did.
fn runs(logs: &Mutex<Option<Vec<String>>>, query: impl FnOnce()) -> usize {
    *logs.lock() = Some(Vec::new());
    query();
    let entries = logs.lock().take().expect("the log is on");
    entries
        .iter()
        .filter(|e| e.contains("WillExecute") && e.contains("doc_reference_targets("))
        .count()
}

/// The table follows the signatures it reads and not the bodies beside them.
#[test]
fn an_edit_of_another_files_body_leaves_the_table_as_it_was() {
    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let (other, _) = db.add_file_at("B.java", "class B { void f() {} }", Language::Java);
    let source = "/** {@link B#f()} */ class A {}";
    let (file, _) = db.add_file_at("A.java", source, Language::Java);
    db.seal_workspace();
    let member = |db: &TestDb| {
        let targets = doc_reference_targets(db.db(), file);
        targets
            .iter()
            .any(|r| matches!(r.target, JavaDocTarget::Member { .. }))
    };
    assert_eq!(runs(&logs, || assert!(member(&db))), 1);
    assert_eq!(runs(&logs, || assert!(member(&db))), 0, "nothing changed");
    db.set_file_text(other, "class B { void f() { int x = 1; } }");
    assert_eq!(runs(&logs, || assert!(member(&db))), 0, "a body changed");
    db.set_file_text(other, "class B { void f(int x) {} }");
    assert_eq!(
        runs(&logs, || assert!(!member(&db))),
        1,
        "a signature changed"
    );
}

/// The capacity bounds how many files' tables outlive a revision.
#[test]
fn the_memo_capacity_bounds_the_tables_kept() {
    for (capacity, recomputed) in [(1, 1), (2, 0)] {
        let logs = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let source = "/** {@link #f()} */ class A { void f() {} }";
        let (one, _) = db.add_file_at("p/A.java", source, Language::Java);
        let (two, _) = db.add_file_at("q/A.java", source, Language::Java);
        let (other, _) = db.add_file_at("r/B.java", "class B {}", Language::Java);
        db.seal_workspace();
        set_memo_capacity(db.db_mut(), capacity);
        let query = |db: &TestDb| {
            doc_reference_targets(db.db(), one);
            doc_reference_targets(db.db(), two);
        };
        query(&db);
        db.set_file_text(other, "class B { }");
        assert_eq!(
            runs(&logs, || query(&db)),
            recomputed,
            "capacity {capacity}"
        );
    }
}
