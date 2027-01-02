// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextRange;
use vlie_ide_declaration_rendering::documentation_targets::document_link_destination;
use vlie_ide_navigation_targets::structure_links::document_links;
use vlie_ide_symbol_queries::Destination;
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_salsa::{SourceFile, TestDb};

#[test]
fn text_blocks_and_doc_comments_have_distinct_links() {
    let text = "class A { String s = \"\"\"\nhttp://x\n\"\"\"; /** {@link A} {@linkplain A#f()}\n@see A */ void f() {} }";
    let mut db = TestDb::new();
    let file = SyntaxDocument::File(db.add_java(text).0);
    db.seal_workspace();
    let links = document_links(db.db(), &file);
    let names: Vec<_> = links.iter().map(|(range, _)| &text[*range]).collect();
    assert_eq!(names, ["http://x", "A", "A#f()", "A"]);
    let SyntaxDocument::File(file) = file else {
        unreachable!()
    };
    for ((range, _), name) in links.iter().skip(1).zip(["A", "f", "A"]) {
        let Some(Destination::Workspace(target)) = document_link_destination(db.db(), file, *range)
        else {
            panic!("no declaration for {:?}", &text[*range])
        };
        assert_eq!(&text[target.focus_range], name);
    }
    let text = "/** {@link #f()} */ class A { void f() {} }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let links = document_links(db.db(), &SyntaxDocument::File(file));
    let Some(Destination::Workspace(target)) = document_link_destination(db.db(), file, links[0].0)
    else {
        panic!("missing method")
    };
    assert_eq!(&text[target.focus_range], "f");

    let text = "/** See [K] */ class K";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let links = document_links(db.db(), &SyntaxDocument::File(file));
    assert_eq!(links.len(), 1);
    assert!(document_link_destination(db.db(), file, links[0].0).is_some());
}

/// The text each document link at `needle`-prefixed references leads to.
fn targets(db: &vlie_salsa::TestDb, file: SourceFile, text: &str) -> Vec<String> {
    document_links(db.db(), &SyntaxDocument::File(file))
        .into_iter()
        .map(
            |(range, _)| match document_link_destination(db.db(), file, range) {
                Some(Destination::Workspace(t)) => text_of(db, t.file, t.focus_range, text),
                _ => format!("<none {}>", &text[range]),
            },
        )
        .collect()
}

fn text_of(
    db: &vlie_salsa::TestDb,
    file: vlie_core::FileId,
    range: TextRange,
    own: &str,
) -> String {
    let source = db
        .db()
        .lookup_file(file)
        .map(|f| f.content(db.db()).to_string());
    source.as_deref().unwrap_or(own)[range].to_owned()
}

#[test]
fn javadoc_links_reach_constructors_inherited_and_outer_members() {
    let text = "class Base { void inh() {} }\nclass J extends Base {\n  J(int x) {}\n  static void of() {}\n  static class N {\n    /** {@link J#J(int)} {@link J#inh()} {@link #of()} */\n    void g() {}\n  }\n}";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert_eq!(targets(&db, file, text), ["J", "inh", "of"]);
}

#[test]
fn javadoc_links_pick_the_overload_the_signature_names() {
    let text = "class J {\n  void take(int first) {}\n  void take(boolean second) {}\n  /** {@link #take(boolean)} {@link #take(int)} */\n  void g() {}\n}";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let lines: Vec<usize> = document_links(db.db(), &SyntaxDocument::File(file))
        .into_iter()
        .filter_map(|(range, _)| document_link_destination(db.db(), file, range))
        .filter_map(|destination| match destination {
            Destination::Workspace(t) => {
                Some(text[..t.focus_range.start().into()].matches('\n').count())
            }
            _ => None,
        })
        .collect();
    assert_eq!(lines, [2, 1]);
}

/// The references are the parsed ones: of `///` comments too, past type
/// arguments, and never in code or for a parameter's name alone.
#[test]
fn javadoc_links_are_the_references_javac_reads() {
    let text = "class Box<T> {\n  void put(T item) {}\n  /// [the put][Box#put] and `[#put]`\n  /// {@link Box<T>#put}\n  int a;\n  /** {@code {@link #put}} {@link item} */\n  void g(int item) {}\n}";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert_eq!(targets(&db, file, text), ["put", "put", "<none item>"]);
}

/// javac reads a block tag only where it starts a line.
#[test]
fn a_block_tag_in_the_middle_of_a_line_links_nothing() {
    let text = "class A { /** {@link A} and @see A */ void f() {} }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert_eq!(targets(&db, file, text), ["A"]);
}

#[test]
fn javadoc_links_reach_anonymous_class_members() {
    let text = "class J {\n  Object o = new Object() {\n    void take() {}\n    /** {@link #take()} */\n    int q;\n  };\n}";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert_eq!(targets(&db, file, text), ["take"]);
}

#[test]
fn kdoc_links_reach_parameters_members_and_top_level_callables() {
    let text = "package p\nimport q.imported\nfun top() {}\nopen class Base { fun inh() {} }\nclass K : Base() {\n  fun of() {}\n  class N {\n    /** [of] [inh] [top] [imported] [arg] [K.of] */\n    fun g(arg: Int) {}\n  }\n}";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.add_file_at(
        "Q.kt",
        "package q\nfun imported() {}\n",
        vlie_core::Language::Kotlin,
    );
    db.seal_workspace();
    assert_eq!(
        targets(&db, file, text),
        ["of", "inh", "top", "imported", "arg", "of"]
    );
}

/// The line, from one, of the text each link of `file` leads to, with that
/// text, in `text` itself.
fn places(db: &TestDb, file: SourceFile, text: &str) -> Vec<String> {
    document_links(db.db(), &SyntaxDocument::File(file))
        .into_iter()
        .map(
            |(range, _)| match document_link_destination(db.db(), file, range) {
                Some(Destination::Workspace(t)) => {
                    assert!(t.file == file.file_id(db.db()), "{}", &text[range]);
                    let line = text[..t.focus_range.start().into()].matches('\n').count() + 1;
                    format!("{} {line}", &text[t.focus_range])
                }
                _ => format!("<none {}>", &text[range]),
            },
        )
        .collect()
}

/// The parameter types of a KDoc link pick the overload, of a member, of a
/// constructor and at the top level.
#[test]
fn kdoc_links_pick_the_overload_their_parameter_types_name() {
    let text = "package p
class Left
class Right
fun topLevel(left: Left) {}
fun topLevel(right: Right) {}
class K(left: Left) {
    constructor(right: Right) : this(Left())
    fun f(left: Left) {}
    fun f(right: Right) {}
    /** [f(Right)] [f(Left)] [f] [K.f(Right)] [f(K)] [topLevel(Right)] [topLevel(Left)]
     * [topLevel(K)] [topLevel()] [K(Right)] [K(K)] */
    fun g() {}
}";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    assert_eq!(
        places(&db, file, text),
        [
            "f 9",
            "f 8",
            "f 8",
            "f 9",
            "<none f(K)>",
            "topLevel 5",
            "topLevel 4",
            "<none topLevel(K)>",
            "<none topLevel()>",
            "constructor 7",
            "<none K(K)>",
        ]
    );
}

/// A class that a body declares, and each kind of member it has.
#[test]
fn javadoc_links_reach_a_class_of_a_body_and_its_members() {
    let text = "class J {
  void m() {
    class In {
      In(int a) {}
      int q;
    }
    class Default {}
    enum E { ONE }
    record R(int part) {}
    class Use {
      /** {@link In} {@link In#In(int)} {@link In#In()} {@link In#q} {@link Default#Default()}
       * {@link E#ONE} {@link E#values()} {@link R#part} {@link R#part()} {@link R#R(int)}
       * {@link In#gone} {@link Use} */
      int x;
    }
  }
}";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert_eq!(
        places(&db, file, text),
        [
            "In 3",
            "In 4",
            "<none In#In()>",
            "q 5",
            "Default 7",
            "ONE 8",
            "E 8",
            "part 9",
            "part 9",
            "R 9",
            "<none In#gone>",
            "Use 10",
        ]
    );
}
