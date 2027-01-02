// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use rowan::TextSize;
use vlie_core::Language;
use vlie_ide_declaration_rendering::hover::*;
use vlie_ide_declaration_rendering::render::{library_signature, type_ref_text};
use vlie_item_tree::TypeRef;
use vlie_salsa::{AvailabilityLevel, TestDb};

/// REQ-8706: hover on a library method shows its parameters by the
/// names its source archive gives, else by type, never `argN`.
#[test]
fn a_library_method_hover_shows_source_names_or_else_types() {
    let text = "import p.Box;\nclass U { void f(Box box) { box.put(\"k\", 1); } }";
    for (source, expected) in [
        (None, "put(String, int)"),
        (
            Some(vlie_ide_tests::test_jar::BOX_SOURCE),
            "put(String key, int count)",
        ),
    ] {
        let (db, file) = super::mocked_library_queries::nameless_box(text, source, Language::Java);
        let offset = TextSize::from(text.find("put").unwrap() as u32 + 1);
        let markdown = hover(db.db(), file, offset).unwrap().markdown;
        assert!(markdown.contains(expected), "{markdown}");
        assert!(!markdown.contains("arg0"), "{markdown}");
    }
}

/// Java platform types have the same declaration in hover and signature help.
#[test]
fn kotlin_library_hover_and_signature_help_show_platform_types() {
    let text = "import p.Box\nfun f(box: Box) { box.put(\"a\", 1) }";
    let (db, file) = super::mocked_library_queries::nameless_box(text, None, Language::Kotlin);
    let start = text.find("put(").unwrap() as u32;
    let hovered = hover(db.db(), file, TextSize::from(start + 1)).unwrap();
    let expected = "fun put(String!, Int): Unit";
    assert!(hovered.markdown.contains(expected), "{}", hovered.markdown);
    let help =
        vlie_ide_signature::signature_help(db.db(), file, TextSize::from(start + 4)).unwrap();
    assert_eq!(help.signatures[0].label, expected);
}

/// Cross-language source hover keeps Java's platform return type in Kotlin.
#[test]
fn java_return_type_uses_the_hovered_language() {
    let mut db = TestDb::new();
    let java = "package p; public class Lib { public String read() { return null; } }";
    let java_file = db.add_java(java).0;
    let kotlin = "import p.Lib\nfun call(lib: Lib) = lib.read()";
    let kotlin_file = db.add_kotlin(kotlin).0;
    db.seal_workspace();
    let java_hover = hover(
        db.db(),
        java_file,
        TextSize::from(java.find("read").unwrap() as u32 + 1),
    )
    .unwrap();
    assert!(
        java_hover.markdown.contains("String read()"),
        "{}",
        java_hover.markdown
    );
    let kotlin_hover = hover(
        db.db(),
        kotlin_file,
        TextSize::from(kotlin.find("read").unwrap() as u32 + 1),
    )
    .unwrap();
    assert!(
        kotlin_hover.markdown.contains("fun read(): String!"),
        "{}",
        kotlin_hover.markdown
    );
}

#[test]
fn kotlin_hover_maps_java_lang_names_without_a_jdk_and_respects_shadowing() {
    let mut db = TestDb::new();
    db.add_java(
        "package p; public class Lib { public Integer when() { return null; } public Object get() { return null; } }",
    );
    db.add_java("package q; public class Object {}");
    db.add_java("package q; public class Other { public Object read() { return null; } }");
    let text = "import p.Lib\nimport q.Other\nfun call(lib: Lib, other: Other) { lib.`when`(); lib.get(); other.read() }";
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    for (name, expected) in [
        ("when", "fun `when`(): Int!"),
        ("get", "fun get(): Any!"),
        ("read", "fun read(): Object!"),
    ] {
        let offset = TextSize::from(text.find(name).unwrap() as u32 + 1);
        let result = hover(db.db(), file, offset).unwrap_or_else(|| panic!("no hover for {name}"));
        assert!(
            result.markdown.contains(expected),
            "{name}: {}",
            result.markdown
        );
    }
}

#[test]
fn java_hover_reads_the_resolved_jvm_facade_member() {
    let mut db = TestDb::new();
    db.add_file_at("api/Api.kt", "package api\nclass A\nobject Single\nval top: Int = 1\nfun first(n: Int): Int = n\nfun second(s: String, xs: IntArray): String = s\nfun inferred() = 1\nfun A.ext(vararg xs: Int, last: String): A = this", Language::Kotlin);
    let text = "import api.ApiKt; import api.A; import api.Single; class U { void f(A a) { ApiKt.first(1); ApiKt.second(\"x\", new int[0]); ApiKt.inferred(); ApiKt.getTop(); ApiKt.ext(a, new int[0], \"x\"); } }";
    let file = db.add_java(text).0;
    db.seal_workspace();
    for (name, expected) in [
        ("Single", "class Single"),
        ("first", "int first(int n)"),
        ("second", "String second(String s, int[] xs)"),
        ("inferred", "int inferred()"),
        ("getTop", "int getTop()"),
        ("ext", "A ext(A $this$ext, int[] xs, String last)"),
    ] {
        let offset = TextSize::from(text.find(name).unwrap() as u32 + 1);
        let result = hover(db.db(), file, offset).unwrap();
        assert!(
            result.markdown.contains(expected),
            "{name}: {}",
            result.markdown
        );
    }
}

#[test]
fn kotlin_hover_and_signature_help_preserve_java_void_and_platform_substitution() {
    let mut db = TestDb::new();
    db.add_java("package api; public class Base<E> { public E get(E e) { return e; } public void add(E e) {} }");
    let text = "import api.Base\nclass S\nfun call(b: Base<S>, s: S) { b.get(s); b.add(s) }";
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let class = hover(
        db.db(),
        file,
        TextSize::from(text.find("Base").unwrap() as u32 + 1),
    )
    .unwrap();
    assert!(
        class.markdown.contains("class Base<E>"),
        "{}",
        class.markdown
    );
    for (name, declaration, instantiated) in [
        ("get", "fun get(e: E!): E!", "fun get(e: S!): S!"),
        ("add", "fun add(e: E!): Unit", "fun add(e: S!): Unit"),
    ] {
        let start = text.find(name).unwrap();
        let result = hover(db.db(), file, TextSize::from(start as u32 + 1)).unwrap();
        assert!(result.markdown.contains(declaration), "{}", result.markdown);
        let help = vlie_ide_signature::signature_help(
            db.db(),
            file,
            TextSize::from((start + name.len() + 1) as u32),
        )
        .unwrap();
        assert_eq!(help.signatures[help.active_signature].label, instantiated);
    }
}

#[test]
fn kotlin_hover_signature_marks_nullable_arrays() {
    use vlie_type_model::Nullability;

    for (nullable, expected) in [
        (Nullability::Nullable, "Array<String!>?"),
        (Nullability::Unknown, "Array<String!>!"),
    ] {
        let ty = TypeRef::Array {
            element: Box::new(TypeRef::named([], vlie_item_tree::Name::new("String"))),
            nullable,
        };
        assert_eq!(type_ref_text(&ty, true), expected);
    }
}

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

/// REQ-2542: a member called on a lambda's implicit `it` names its
/// declaration, whatever gives the lambda its parameter.
#[test]
fn a_member_of_the_implicit_it_hovers_as_its_declaration() {
    let text = "class Box { fun size(): Int = 1 }\n\
                fun interface Sizer { fun of(box: Box): Int }\n\
                fun sized(s: Sizer) {}\n\
                val typed: (Box) -> Int = { it.size() }\n\
                val extended: Box.(Box) -> Int = { it.size() }\n\
                fun f() { sized { it.size() } }\n\
                val made = Sizer { it.size() }\n\
                fun outer(): (Box) -> Int = { object { fun n() = it.size() }; 1 }\n\
                fun inner(): (Box) -> Int = { val task = { it.size() }; task() }\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    for nth in 0..6 {
        let offset = at(text, "it.size", nth) + TextSize::from(4);
        let found = hover(db.db(), file, offset).unwrap_or_else(|| panic!("hover {nth}"));
        assert!(
            found.markdown.contains("fun size(): Int") && found.markdown.contains("Box"),
            "{nth}: {}",
            found.markdown
        );
    }
}

/// REQ-2542: `it` in `Box.(Int) -> Unit` is the `Int` parameter, not the
/// receiver.
#[test]
fn the_implicit_it_of_a_receiver_function_type_is_its_parameter() {
    let text = "class Box { fun size(): Int = 1 }\n\
                class Count { fun up(by: Int): Int = by }\n\
                val extended: Box.(Count) -> Unit = { it.up(size()) }\n\
                val counted: Box.(Int) -> Unit = { val n = it; n }\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    for (needle, expected) in [
        ("up(size", "fun up(by: Int): Int"),
        ("size())", "fun size(): Int"),
        ("n = it", "val n: Int"),
    ] {
        let found = hover(db.db(), file, at(text, needle, 0)).unwrap();
        assert!(
            found.markdown.contains(expected),
            "{needle}: {}",
            found.markdown
        );
    }
}

#[test]
fn java_hover_uses_the_bodies_after_an_annotated_recovery_boundary() {
    let text = "class A { void a() { int x;\n\
                @Override public int hashCode() { return 1; }\n\
                public int foo(int pfoo) { return pfoo; }\n\
                public long bar(long pbar) { return pbar; }\n\
                public int baz(int pbaz) { return pbaz; } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    for (name, expected) in [
        ("pfoo", "int pfoo"),
        ("pbar", "long pbar"),
        ("pbaz", "int pbaz"),
    ] {
        let found = hover(db.db(), file, at(text, name, 1)).unwrap();
        assert!(
            found.markdown.contains(expected),
            "{name}: {}",
            found.markdown
        );
    }
}

#[test]
fn early_hover_uses_only_written_declarations() {
    use vlie_salsa::AvailabilityLevel::*;
    for (language, text) in [
        (
            Language::Java,
            "/** Docs */ class Box { void f() { int count = 0; var inferred = count; } }",
        ),
        (
            Language::Kotlin,
            "/** Docs */ class Box { fun f() { val count: Int = 0; val inferred = count } }",
        ),
    ] {
        let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs_at(logs.clone(), Lexical);
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let show = |db: &TestDb, name| hover(db.db(), file, at(text, name, 0));
        assert!(show(&db, "Box").is_none());
        db.set_availability(OpenFilesParsed);
        *logs.lock() = Some(Vec::new());
        let header = show(&db, "Box").unwrap();
        assert!(header.markdown.contains("class Box") && header.markdown.contains("Docs"));
        assert!(show(&db, "count").is_none());
        assert!(
            !logs
                .lock()
                .as_ref()
                .unwrap()
                .join("")
                .contains("workspace_type_index")
        );
        db.set_availability(FullyParsed);
        let written = show(&db, "count").unwrap();
        assert!(
            written.markdown.to_lowercase().contains("int"),
            "{written:?}"
        );
        assert!(show(&db, "inferred").is_none());
        let queries = logs.lock().take().unwrap().join("");
        assert!(!queries.contains("inference("), "{queries}");
    }
}

#[test]
fn hover_links_the_parsed_reference_a_javadoc_writes() {
    let text = "class A<T> {\n  void put(T item) {}\n  /** {@link A<T>#put} and {@link item}. */\n  void run(int item) {}\n  void use() { run(1); }\n}";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let uri = |destination: &vlie_ide_symbol_queries::navigation::Destination| match destination {
        vlie_ide_symbol_queries::navigation::Destination::Workspace(target) => {
            Some(format!("vlie:{}", &text[target.focus_range]))
        }
        vlie_ide_symbol_queries::navigation::Destination::Library(_) => None,
    };
    let linked = hover_linked(db.db(), file, at(text, "run(1)", 0), Some(&uri))
        .unwrap()
        .markdown;
    assert!(linked.contains("](vlie:put)"), "{linked}");
    assert!(!linked.contains("](vlie:item)"), "{linked}");
}

/// REQ-9843: a hover links the references of a doc comment that
/// resolve, Javadoc `{@link}`, `{@linkplain}` and `@see` and KDoc
/// `[name]`, and shows the rest as code.
#[test]
fn hover_links_resolved_documentation_references() {
    for (language, text, name) in [
        (
            Language::Java,
            "class B { void g() {} }\nclass A {\n  /** Runs {@link B#g()}, {@linkplain B the type} and {@link Nope}.\n   * @see B */\n  void run() {}\n  void use() { run(); }\n}",
            "run();",
        ),
        (
            Language::Kotlin,
            "class B { fun g() {} }\nclass A {\n  /** Runs [B.g], [B] and [Nope]. */\n  fun run() {}\n  fun use() { run() }\n}",
            "run() }",
        ),
        (
            Language::Java,
            "class B { void g() {} }\nclass A {\n  /// Runs {@link B#g()}, {@linkplain B the type} and {@link Nope}.\n  /// @see B\n  void run() {}\n  void use() { run(); }\n}",
            "run();",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let uri = |destination: &vlie_ide_symbol_queries::navigation::Destination| match destination
        {
            vlie_ide_symbol_queries::navigation::Destination::Workspace(target) => {
                Some(format!("vlie:{}", &text[target.focus_range]))
            }
            vlie_ide_symbol_queries::navigation::Destination::Library(_) => None,
        };
        let offset = at(text, name, 0);
        let linked = hover_linked(db.db(), file, offset, Some(&uri))
            .unwrap()
            .markdown;
        assert!(linked.contains("(vlie:g)"), "{linked}");
        assert!(linked.contains("(vlie:B)"), "{linked}");
        assert!(
            !linked.contains("(vlie:Nope)") && linked.contains("Nope"),
            "{linked}"
        );
        let plain = hover(db.db(), file, offset).unwrap().markdown;
        assert!(
            !plain.contains("](vlie:") && !plain.contains("]("),
            "{plain}"
        );
        if language == Language::Java {
            assert!(linked.contains("- [`B`](vlie:B)"), "{linked}");
        }
    }
}

/// REQ-1342: before inference a Java variable shows the type it was
/// declared with, the dimensions its own declarator or parameter adds
/// and a variable arity included, which declarators sharing one type
/// don't share.
#[test]
fn early_hover_shows_each_declarator_its_own_dimensions() {
    let text = "class Box { void f(int grid[][], String... rest) { int a[], b = 0; } }";
    let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs_at(logs.clone(), vlie_salsa::AvailabilityLevel::FullyParsed);
    let file = db.add_java(text).0;
    db.seal_workspace();
    *logs.lock() = Some(Vec::new());
    for (name, shown) in [
        ("a[]", "int[] a"),
        ("b =", "int b"),
        ("grid", "int[][] grid"),
        ("rest", "String... rest"),
    ] {
        let found = hover(db.db(), file, at(text, name, 0)).unwrap();
        assert!(found.markdown.contains(shown), "{name}: {}", found.markdown);
    }
    let queries = logs.lock().take().unwrap().join("");
    assert!(!queries.contains("inference("), "{queries}");
}

/// REQ-1334, ADR-0766: a name in an annotation's element value has the
/// hover of its declaration.
#[test]
fn names_in_element_values_have_a_hover() {
    let text = vlie_ide_tests::test_fixtures::ELEMENT_VALUES;
    let mut db = TestDb::new();
    let file = db
        .add_file_at("q/U.java", text, vlie_salsa::Language::Java)
        .0;
    db.seal_workspace();
    for (needle, shows) in [
        ("C.class", "class C"),
        ("Inner.K", "class Inner"),
        ("K)", "int K"),
        ("W)", "W"),
        ("V; }", "V"),
    ] {
        let shown = hover(db.db(), file, at(text, needle, 0))
            .unwrap_or_else(|| panic!("{needle} has no hover"));
        assert!(
            shown.markdown.contains(shows),
            "{needle}: {}",
            shown.markdown
        );
        assert_eq!(shown.range.start(), at(text, needle, 0));
    }
}

#[test]
fn a_method_shows_its_header_container_and_doc() {
    let text = "package p;\nclass A {\n  /**\n   * Adds {@code n} twice.\n   * <p>Fast.\n   \
                * @param n the count\n   * @return the sum\n   */\n  @Deprecated\n  \
                public static int twice(int n, String... rest) { return n + n; }\n  \
                int f() { return twice(2); }\n}";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let shown = hover(db.db(), file, at(text, "twice(2", 0)).unwrap();
    assert_eq!(
        shown.markdown,
        "```java\npublic static int twice(int n, String... rest)\n```\n\n*p.A*\n\n---\n\n\
         Adds `n` twice.\n\nFast.\n\n**Parameters**\n- `n` the count\n\n**Returns** the sum"
    );
    assert_eq!(shown.range.start(), at(text, "twice(2", 0));
}

#[test]
fn a_local_shows_its_inferred_type_in_the_file_language() {
    let text = "class Box {}\nclass A { void f() { var b = new Box(); b.hashCode(); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let shown = hover(db.db(), file, at(text, "b =", 0)).unwrap();
    assert_eq!(shown.markdown, "```java\nBox b\n```");

    let kotlin = "class Box\nfun f() { val b = Box(); b.hashCode() }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(kotlin).0;
    db.seal_workspace();
    let shown = hover(db.db(), file, at(kotlin, "b.hash", 0)).unwrap();
    assert_eq!(shown.markdown, "```kotlin\nval b: Box\n```");
}

/// RES-1078 F4: capture conversion gives each use of a `G<?>` local its
/// own captured type, and hover shows the declared one (REQ-1342).
#[test]
fn a_local_shows_its_declared_type_not_a_uses_captured_type() {
    let text = "class G<T> { T get() { return null; } }\n\
                class A { void f(G<?> g) { G<?> h = g; h.get(); g.get(); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let shown = hover(db.db(), file, at(text, "h.get", 0)).unwrap();
    assert_eq!(shown.markdown, "```java\nG<?> h\n```");
    let shown = hover(db.db(), file, at(text, "g.get", 0)).unwrap();
    assert_eq!(shown.markdown, "```java\nG<?> g\n```");
}

/// BUG-0926: a Kotlin function's hover shows its signature without its
/// expression body, and an enum entry's without the comma after it
/// (REQ-8767).
#[test]
fn a_kotlin_function_stops_at_its_expression_body_and_an_entry_at_its_comma() {
    let text = "package k\nenum class Color(val rgb: Int) {\n  RED(1), GREEN(2);\n  \
                fun hex(): String = \"#\" + rgb\n}";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let shown = |needle: &str| {
        let markdown = hover(db.db(), file, at(text, needle, 0)).unwrap().markdown;
        markdown.lines().nth(1).unwrap_or_default().to_owned()
    };
    assert_eq!(shown("hex"), "fun hex(): String");
    assert_eq!(shown("RED"), "RED(1)");
}

/// A named argument's `=` belongs to the argument, not to a body.
#[test]
fn a_named_argument_stays_in_the_header() {
    let text = "package k\nopen class Base(val x: Int)\nclass C : Base(x = 1) {}\n\
                enum class Color(val rgb: Int) {\n  RED(rgb = 1);\n}";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let shown = |needle: &str| {
        let markdown = hover(db.db(), file, at(text, needle, 0)).unwrap().markdown;
        markdown.lines().nth(1).unwrap_or_default().to_owned()
    };
    assert_eq!(shown("RED"), "RED(rgb = 1)");
    assert_eq!(shown("C :"), "class C : Base(x = 1)");
}

#[test]
fn a_kotlin_property_stops_at_its_initializer() {
    let text = "package k\nclass C {\n  /** The size. */\n  val size: Int = 3\n}";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let shown = hover(db.db(), file, at(text, "size", 1)).unwrap();
    assert_eq!(
        shown.markdown,
        "```kotlin\nval size: Int\n```\n\n*k.C*\n\n---\n\nThe size."
    );
}

#[test]
fn a_doc_comment_on_its_own_line_before_a_plain_method_is_found() {
    let text = "class A {\n  /** Counts. */\n  int count() { return 0; }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let shown = hover(db.db(), file, at(text, "count", 0)).unwrap();
    assert!(shown.markdown.ends_with("Counts."), "{}", shown.markdown);
}

#[test]
fn a_markdown_doc_comment_is_shown_as_commonmark() {
    let text = "class A {\n  /// Counts the `items`.\n  ///\n  /// - one\n  ///   - two\n  /// @param n how many\n  /// @return the count\n  int count(int n) { return n; }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let shown = hover(db.db(), file, at(text, "count(int", 0)).unwrap();
    assert!(
        shown.markdown.ends_with(
            "Counts the `items`.\n\n- one\n  - two\n\n**Parameters**\n- `n` how many\n\n**Returns** the count"
        ),
        "{}",
        shown.markdown
    );
}

#[test]
fn a_markdown_doc_comment_keeps_its_code_as_written() {
    let text = "class A {\n  /// Run it:\n  ///\n  /// ```java\n  /// @Override\n  /// void f() { {@code x} }\n  /// ```\n  ///\n  /// Then `{@code y}` and {@code z}.\n  /// @param n how many\n  int count(int n) { return n; }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let shown = hover(db.db(), file, at(text, "count(int", 0)).unwrap();
    assert!(
        shown.markdown.contains(
            "Run it:\n\n```java\n@Override\nvoid f() { {@code x} }\n```\n\nThen `{@code y}` and `z`."
        ),
        "{}",
        shown.markdown
    );
    assert!(
        shown.markdown.ends_with("**Parameters**\n- `n` how many"),
        "{}",
        shown.markdown
    );
}

#[test]
fn a_markdown_doc_comment_drops_exactly_three_slashes() {
    for (comment, expected) in [
        ("////// x", "\n/// x"),
        ("/// first\n  /// second", "\nfirst\nsecond"),
    ] {
        let text = format!("class A {{\n  {comment}\n  int count() {{ return 0; }}\n}}\n");
        let mut db = TestDb::new();
        let file = db.add_java(&text).0;
        db.seal_workspace();
        let shown = hover(db.db(), file, at(&text, "count()", 0)).unwrap();
        assert!(
            shown.markdown.ends_with(expected),
            "{comment}: {}",
            shown.markdown
        );
    }
}

#[test]
fn kotlin_reads_kdoc_only() {
    let text =
        "/// not documentation\nfun plain() {}\n/** KDoc. */\n/// a note\nfun documented() {}\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let plain = hover(db.db(), file, at(text, "plain", 0)).unwrap();
    assert!(!plain.markdown.contains("---"), "{}", plain.markdown);
    let documented = hover(db.db(), file, at(text, "documented", 0)).unwrap();
    assert!(
        documented.markdown.ends_with("KDoc."),
        "{}",
        documented.markdown
    );
}

#[test]
fn a_comment_edit_runs_the_doc_comment_query_again_once() {
    let text = "class A {\n  /** Counts. */\n  int count() { return 0; }\n  int other() { return 0; }\n}\n";
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let file = db.add_java(text).0;
    db.seal_workspace();
    let runs = |logs: &parking_lot::Mutex<Option<Vec<String>>>| {
        logs.lock()
            .take()
            .unwrap_or_default()
            .iter()
            .filter(|event| event.contains("doc_comment("))
            .count()
    };
    {
        let symbol =
            vlie_ide_symbol_queries::symbol_at(db.db(), file, at(text, "count()", 0)).unwrap();
        *logs.lock() = Some(Vec::new());
        let first = source_documentation(db.db(), &symbol).unwrap();
        assert_eq!(&*first, "Counts.");
        assert_eq!(runs(&logs), 1);
        // Hover, completion resolve and signature help read the memo.
        *logs.lock() = Some(Vec::new());
        let again = source_documentation(db.db(), &symbol).unwrap();
        let view = vlie_ide_symbol_queries::navigation::symbol_view(db.db(), file);
        let resolved = symbol_documentation(db.db(), view, &symbol, Language::Java).unwrap();
        assert!(resolved.ends_with("Counts."));
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(runs(&logs), 0);
    }
    // An edit to the comment runs the query once and shows the new text.
    let edited_text = text.replace("Counts.", "Counts the items.");
    db.set_file_text(file, &edited_text);
    let symbol =
        vlie_ide_symbol_queries::symbol_at(db.db(), file, at(&edited_text, "count()", 0)).unwrap();
    *logs.lock() = Some(Vec::new());
    let edited = source_documentation(db.db(), &symbol).unwrap();
    assert_eq!(&*edited, "Counts the items.");
    assert_eq!(runs(&logs), 1);
}

/// REQ-8767: a constructor's signature has no return type, though its
/// class file declares a void JVM result.
#[test]
fn a_library_constructor_shows_no_return_type() {
    use vlie_declaration_index::ClassViewKey;
    use vlie_hir_queries::{DefKind, MemberId};
    use vlie_ide_declaration_rendering::library::{
        class_stub, library_location_in, library_symbol_at, type_in_archive,
    };
    use vlie_test_mocks::MemoryBinaryArchiveReader;

    let bytes =
        include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/java-fixtures.jar");
    let mut reader = MemoryBinaryArchiveReader::default();
    let entry = reader.insert_archive("virtual/constructors.jar".into(), bytes);
    let db = super::mocked_library_queries::binary_db(reader, vec![entry]);
    let view = ClassViewKey::POOL;
    let owner = type_in_archive(db.db(), 0, "com.example", &["Dog".into()]).unwrap();
    let stub = class_stub(db.db(), 0, &smol_str::SmolStr::new("com/example/Dog.class")).unwrap();
    let (index, _) = stub
        .members
        .iter()
        .enumerate()
        .find(|(_, member)| {
            member.name == "<init>" && member.jvm_descriptor == "(Ljava/lang/String;)V"
        })
        .expect("the compiled Dog(String) constructor");
    let symbol = DefKind::Constructor(MemberId::new(owner, u32::try_from(index).unwrap()));
    assert_eq!(
        library_signature(db.db(), view, &symbol, false).unwrap(),
        "Dog(String)"
    );
    let destination = library_location_in(db.db(), view, &symbol).unwrap();
    assert_eq!(&destination.document.text[destination.focus_range], "Dog");
    let at = destination.focus_range.start() + TextSize::from(1);
    let (found, _) = library_symbol_at(db.db(), &destination.document, at).unwrap();
    assert!(
        found == symbol,
        "generated declaration must identify its constructor"
    );
}

/// The same constructor reaches the renderer through an ordinary Java call.
#[test]
fn a_java_library_constructor_use_shows_its_declared_signature() {
    use vlie_hir_queries::DefKind;
    use vlie_test_mocks::{MemoryBinaryArchiveReader, class_file};

    let text = "import com.example.Dog; class A { Object f() { return new Dog(\"x\"); } }";
    let (mut db, file) = TestDb::single_java(text);
    db.seal_workspace();
    let mut reader = MemoryBinaryArchiveReader::default();
    let bytes =
        include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/java-fixtures.jar");
    let library = reader.insert_archive("virtual/constructors.jar".into(), bytes);
    let mut object = class_file("java/lang/Object", 52);
    // Object alone has no superclass. The fixture writes seven u16 words
    // after its constant pool; the third word is the superclass index.
    let super_class = object.len() - 10;
    object[super_class..super_class + 2].copy_from_slice(&0u16.to_be_bytes());
    let string = class_file("java/lang/String", 52);
    let core = reader.insert_zip(
        "virtual/java-lang.jar".into(),
        &[
            ("java/lang/Object.class", &object),
            ("java/lang/String.class", &string),
        ],
    );
    reader.install(db.db_mut(), vec![library, core]);
    super::mocked_library_queries::install_sources(
        &mut db,
        &[],
        std::path::Path::new("virtual/constructors-sources.jar"),
    );

    let offset = at(text, "Dog", 1);
    let symbol = vlie_ide_symbol_queries::symbol_at(db.db(), file, offset).unwrap();
    assert!(
        matches!(symbol, DefKind::Constructor(_)),
        "new Dog must select the constructor"
    );
    let view = vlie_ide_symbol_queries::navigation::symbol_view(db.db(), file);
    assert_eq!(
        library_signature(db.db(), view, &symbol, false).unwrap(),
        "Dog(String)"
    );
    let shown = hover(db.db(), file, offset).unwrap();
    assert!(shown.markdown.contains("Dog(String)"), "{}", shown.markdown);
}

#[test]
fn package_and_type_parameter_references_have_headers() {
    let text = "package demo.api; class A<T extends A> { T item; }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let shown = hover(db.db(), file, at(text, "api", 0)).unwrap();
    assert!(
        shown.markdown.contains("package demo.api"),
        "{}",
        shown.markdown
    );
    for index in 0..2 {
        let shown = hover(db.db(), file, at(text, "T", index)).unwrap();
        assert!(shown.markdown.contains("T extends A"), "{}", shown.markdown);
    }
}

#[test]
fn smart_cast_hover_is_local_to_the_guarded_use() {
    let text = "open class Base\nclass Sub : Base()\nfun f(x: Base) { if (x is Sub) { x.hashCode() }; x.hashCode() }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    for (index, ty) in [(0, "Sub"), (1, "Base")] {
        let shown = hover(db.db(), file, at(text, "x.hash", index)).unwrap();
        assert!(
            shown.markdown.contains(&format!("x: {ty}")),
            "{}",
            shown.markdown
        );
    }
}

/// The header of each declaration of `text`, in source order.
fn headers(language: Language, text: &str) -> Vec<String> {
    let mut db = TestDb::new();
    let file = db.add_file_lang(text, language).0;
    db.seal_workspace();
    let shown = |name: &str| {
        let markdown = hover(db.db(), file, at(text, name, 0)).unwrap().markdown;
        markdown.lines().nth(1).unwrap_or_default().to_owned()
    };
    text.split(|c: char| !c.is_alphanumeric() && c != '`')
        .filter(|word| word.trim_matches('`').starts_with("the"))
        .map(shown)
        .collect()
}

/// A header keeps the spaces that set a type parameter list and a function
/// type apart from what is before them, and drops the others.
#[test]
fn a_header_keeps_its_types_apart() {
    let kotlin = "class A {\n  inline fun <T> theFirst (f: (T) -> Unit, g: List <(Int) -> Int>): (Int) -> Unit = TODO()\n  \
                  fun <T> (T.(Int) -> Unit).theSecond(): suspend (Int) -> Unit = TODO()\n}";
    assert_eq!(
        headers(Language::Kotlin, kotlin),
        [
            "inline fun <T> theFirst(f: (T) -> Unit, g: List<(Int) -> Int>): (Int) -> Unit",
            "fun <T> (T.(Int) -> Unit).theSecond(): suspend (Int) -> Unit",
        ]
    );
    let java = "class A {\n  public <T extends A> T [] theFirst (int [] a, java.util.List <T> b) { return null; }\n}";
    assert_eq!(
        headers(Language::Java, java),
        ["public <T extends A> T[] theFirst(int[] a, java.util.List<T> b)"]
    );
}

/// A property's header ends before its accessors and its delegate, which
/// hold code as an initializer does.
#[test]
fn a_property_header_has_no_accessor_and_no_delegate() {
    let text = "class A {\n  val theFirst: Int get() = 1\n  var theSecond: Int\n    get() { return 1 }\n    set(value) {}\n  \
                val theThird: Int by lazy { theFirst }\n}";
    assert_eq!(
        headers(Language::Kotlin, text)[..3],
        [
            "val theFirst: Int",
            "var theSecond: Int",
            "val theThird: Int"
        ]
    );
}

/// The fields of one Java declaration share its node, and the header of each
/// names that field.
#[test]
fn a_later_java_declarator_has_its_own_header() {
    let text = "class A {\n  int theFirst = 1, theSecond [], theThird;\n}";
    assert_eq!(
        headers(Language::Java, text),
        ["int theFirst", "int theSecond[]", "int theThird"]
    );
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs_at(logs, AvailabilityLevel::OpenFilesParsed);
    let file = db.add_java(text).0;
    db.seal_workspace();
    let early = hover(db.db(), file, at(text, "theThird", 0)).unwrap();
    assert_eq!(early.markdown, "```java\nint theThird\n```");
}

/// A Kotlin local named with a keyword shows the backticks its uses need.
#[test]
fn a_quoted_local_keeps_its_backticks() {
    let text = "fun f() { val `is` = 1; `is`.hashCode() }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let shown = hover(db.db(), file, at(text, "is`.", 0)).unwrap();
    assert_eq!(shown.markdown, "```kotlin\nval `is`: Int\n```");
}

#[test]
fn kotlin_hover_recovers_neighboring_declarations_and_excludes_missing_bindings() {
    let source = "class Value
fun run() {
  val earlier: Value = Value()
  val missing =
  val later: Value = earlier
}";
    let mut db = TestDb::new();
    let file = db.add_kotlin(source).0;
    db.seal_workspace();
    for needle in ["earlier:", "later:"] {
        let got = hover(db.db(), file, at(source, needle, 0)).unwrap();
        assert!(
            got.markdown.contains(&format!("val {} Value", needle)),
            "{}",
            got.markdown
        );
        assert_eq!(&source[got.range], needle.trim_end_matches(':'));
    }
    let missing = at(source, "missing =", 0);
    if let Some(result) = hover(db.db(), file, missing) {
        assert!(
            result.markdown.contains("val missing:"),
            "{}",
            result.markdown
        );
        assert!(
            !result.markdown.contains("val later"),
            "{}",
            result.markdown
        );
    }
}
