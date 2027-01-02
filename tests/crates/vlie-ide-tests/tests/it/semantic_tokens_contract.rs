// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_salsa::AvailabilityLevel;
use vlie_test_mocks::TestDb;

use vlie_ide_semantic_tokens::{
    SemanticToken, TOKEN_MODIFIERS, TokenType, modifier, semantic_tokens,
};
use vlie_ide_symbol_queries::archive::LibraryDocument;
use vlie_ide_symbol_queries::document::SyntaxDocument;

/// The bits of a declaration that is its definition too.
const DEFINED: u32 = modifier::DECLARATION | modifier::DEFINITION;

fn classes(text: &str, tokens: &[SemanticToken]) -> Vec<(String, TokenType, u32)> {
    tokens
        .iter()
        .map(|t| (text[t.range].to_owned(), t.kind, t.modifiers))
        .collect()
}

fn class_at(text: &str, tokens: &[SemanticToken], needle: &str, nth: usize) -> (TokenType, u32) {
    let start = TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32);
    let token = tokens
        .iter()
        .find(|t| t.range.start() == start)
        .unwrap_or_else(|| panic!("no token at {needle:?}: {:?}", classes(text, tokens)));
    (token.kind, token.modifiers)
}

/// An operator that calls a function is an `operator`, never a function's
/// name.
#[test]
fn an_operator_call_is_no_function_name() {
    let text = "class V { operator fun plus(o: V) = o\n operator fun contains(o: V) = true }\n\
                fun f(a: V) { a + a\n a in a }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    assert_eq!(class_at(text, &tokens, "in a", 0).0, TokenType::Operator);
    assert_eq!(class_at(text, &tokens, "+ a", 0).0, TokenType::Operator);
}

#[test]
fn lexical_tokens_gain_outline_then_references() {
    use AvailabilityLevel::*;
    let text = "class Box { int value; int f() { return value; } }";
    let mut db = TestDb::at_availability(Lexical);
    let file = db.add_java(text).0;
    db.seal_workspace();
    let tokens = |db: &TestDb| semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    assert!(tokens(&db).is_empty());
    db.set_availability(OpenFilesParsed);
    let lexical = tokens(&db);
    assert_eq!(class_at(text, &lexical, "class", 0).0, TokenType::Keyword);
    assert!(
        classes(text, &lexical)
            .iter()
            .all(|(name, _, _)| name != "Box")
    );
    db.set_availability(FullyParsed);
    let outline = tokens(&db);
    assert_eq!(class_at(text, &outline, "Box", 0).0, TokenType::Class);
    assert_eq!(
        classes(text, &outline)
            .iter()
            .filter(|(name, _, _)| name == "value")
            .count(),
        1
    );
    db.set_availability(FullSemantic);
    assert_eq!(
        class_at(text, &tokens(&db), "value", 1).0,
        TokenType::Property
    );
}

#[test]
fn the_legend_appends_the_custom_modifiers() {
    assert_eq!(
        TOKEN_MODIFIERS[9..],
        [
            "defaultLibrary",
            "smartCast",
            "mutable",
            "extension",
            "nullable",
            "platformType"
        ]
    );
    for (bit, name) in [
        (modifier::DECLARATION, "declaration"),
        (modifier::DEFINITION, "definition"),
        (modifier::DEFAULT_LIBRARY, "defaultLibrary"),
        (modifier::SMART_CAST, "smartCast"),
        (modifier::MUTABLE, "mutable"),
        (modifier::EXTENSION, "extension"),
        (modifier::NULLABLE, "nullable"),
        (modifier::PLATFORM_TYPE, "platformType"),
    ] {
        assert_eq!(TOKEN_MODIFIERS[bit.trailing_zeros() as usize], name);
    }
}

fn kotlin_tokens(text: &str) -> Vec<SemanticToken> {
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    semantic_tokens(db.db(), &SyntaxDocument::File(file), None)
}

/// Whether the `nth` `needle` of `text` carries `bit`.
#[track_caller]
fn has(text: &str, tokens: &[SemanticToken], needle: &str, nth: usize, bit: u32) -> bool {
    class_at(text, tokens, needle, nth).1 & bit != 0
}

/// REQ-9946.
#[test]
fn a_smart_cast_marks_only_the_narrowed_use() {
    let text = "fun f(x: Any, s: String?) {\n  if (x is String) x.length\n  x.hashCode()\n  \
                if (s != null) s.length\n  s?.length\n}";
    let tokens = kotlin_tokens(text);
    let cast = modifier::SMART_CAST;
    assert!(!has(text, &tokens, "x is", 0, cast));
    assert!(has(text, &tokens, "x.length", 0, cast));
    assert!(!has(text, &tokens, "x.hashCode", 0, cast));
    assert!(!has(text, &tokens, "s != null", 0, cast));
    assert!(has(text, &tokens, "s.length", 0, cast));
    assert!(!has(text, &tokens, "s?.length", 0, cast));
}

/// A test the declared type already passes narrows nothing, and neither
/// does one that is impossible.
#[test]
fn a_cast_that_narrows_nothing_is_not_marked() {
    let text = "class C { var p: String? = null\n  fun f(s: String) { if (s is Any) s.length\n    \
                if (p != null) p.length }\n}\n\
                fun g() { var v: Any = 1\n  val run = { v = 2 }\n  if (v is String) v.length\n}";
    let tokens = kotlin_tokens(text);
    let cast = modifier::SMART_CAST;
    assert!(!has(text, &tokens, "s.length", 0, cast));
    assert!(!has(text, &tokens, "p.length", 0, cast));
    assert!(!has(text, &tokens, "v.length", 0, cast));
}

#[test]
fn smart_casts_mark_every_kind_of_name() {
    let text = "open class B\nclass S : B()\nclass C(val p: String?, val q: B) {\n  \
                fun f() { if (p != null) p.length\n    if (this.p != null) this.p.length\n    \
                if (q is S) q.hashCode() }\n}\n\
                fun run(x: (B) -> Unit) {}\n\
                fun g(h: (() -> Unit)?, a: Any) {\n  \
                run { if (it is S) it.hashCode() }\n  if (h != null) h()\n  \
                if (a !is String) return\n  a.length\n  \
                val o = object { fun k() = a.length }\n}";
    let tokens = kotlin_tokens(text);
    let cast = modifier::SMART_CAST;
    assert!(has(text, &tokens, "p.length", 0, cast));
    assert!(has(text, &tokens, "p.length", 1, cast));
    assert!(has(text, &tokens, "q.hashCode", 0, cast));
    assert!(has(text, &tokens, "it.hashCode", 0, cast));
    // The guard's `it` names no symbol, so it has no token at all.
    let guard = TextSize::from(text.find("it is").unwrap() as u32);
    assert!(tokens.iter().all(|t| t.range.start() != guard));
    assert!(has(text, &tokens, "h()", 0, cast));
    assert!(has(text, &tokens, "a.length", 0, cast));
    assert!(has(text, &tokens, "a.length", 1, cast));
}

/// REQ-9946.
#[test]
fn each_use_of_a_var_local_is_mutable() {
    let text = "class C(var p: Int) { fun f(a: Int) {\n  var count = a\n  val total = a\n  \
                var (x, y) = Pair(1, 2)\n  count = count + total + x + y + p\n  count++\n}\n}";
    let tokens = kotlin_tokens(text);
    let mutable = modifier::MUTABLE;
    assert!(has(text, &tokens, "count =", 0, mutable));
    assert!(has(text, &tokens, "count =", 1, mutable));
    assert!(has(text, &tokens, "count + total", 0, mutable));
    assert!(has(text, &tokens, "count++", 0, mutable));
    assert!(has(text, &tokens, "x + y", 0, mutable));
    assert!(has(text, &tokens, "y + p", 0, mutable));
    assert!(!has(text, &tokens, "a\n  val", 0, mutable));
    assert!(!has(text, &tokens, "total + x", 0, mutable));
    // A `var` property is mutable too.
    assert!(has(text, &tokens, "p\n  count++", 0, mutable));
}

#[test]
fn java_tokens_take_no_kotlin_modifier() {
    let text = "class A { void f(Object o) { int n = 0; n++; \
                if (o instanceof String) { o.hashCode(); } if (o != null) o.hashCode(); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    let custom = modifier::SMART_CAST | modifier::NULLABLE | modifier::PLATFORM_TYPE;
    assert!(
        tokens.iter().all(|t| t.modifiers & custom == 0),
        "{:?}",
        classes(text, &tokens)
    );
}

/// BUG-0920: an enum's implied `values` and `valueOf` leave its body's
/// tokens alone, where one token over the whole enum hid them all.
#[test]
fn an_enum_keeps_the_tokens_of_its_body() {
    let text = "enum E { ONE; int size() { return 1; } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    assert!(
        tokens.iter().all(|t| !t
            .range
            .contains_range(TextRange::new(0.into(), TextSize::of(text)))),
        "{:?}",
        classes(text, &tokens)
    );
    assert_eq!(
        class_at(text, &tokens, "size", 0),
        (TokenType::Method, DEFINED)
    );
}

#[test]
fn names_get_the_class_their_declaration_gives() {
    let text = "package p;\n/** Doc. */\nclass A<T> {\n  static final int MAX = 1;\n  int count;\n  \
                void run(T item) { int local = MAX; count = local; outer: for (;;) { break outer; } }\n}";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    assert_eq!(class_at(text, &tokens, "p;", 0), (TokenType::Namespace, 0));
    assert_eq!(
        class_at(text, &tokens, "/**", 0),
        (TokenType::Comment, modifier::DOCUMENTATION)
    );
    assert_eq!(
        class_at(text, &tokens, "A<", 0),
        (TokenType::Class, DEFINED)
    );
    assert_eq!(
        class_at(text, &tokens, "T>", 0),
        (TokenType::TypeParameter, DEFINED)
    );
    assert_eq!(
        class_at(text, &tokens, "T item", 0),
        (TokenType::TypeParameter, 0)
    );
    assert_eq!(
        class_at(text, &tokens, "MAX;", 0),
        (TokenType::Property, modifier::READONLY | modifier::STATIC)
    );
    assert_eq!(
        class_at(text, &tokens, "count =", 0),
        (TokenType::Property, modifier::MODIFICATION)
    );
    assert_eq!(class_at(text, &tokens, "item", 0).0, TokenType::Parameter);
    assert_eq!(
        class_at(text, &tokens, "local;", 0),
        (TokenType::Variable, modifier::READONLY)
    );
    assert_eq!(class_at(text, &tokens, "outer:", 0), (TokenType::Label, 0));
    assert_eq!(class_at(text, &tokens, "outer;", 0), (TokenType::Label, 0));
    assert_eq!(class_at(text, &tokens, "1;", 0), (TokenType::Number, 0));
    assert_eq!(
        class_at(text, &tokens, "static", 0),
        (TokenType::Keyword, 0)
    );
    // Ranges never overlap.
    let all = classes(text, &tokens);
    for pair in tokens.windows(2) {
        assert!(pair[0].range.end() <= pair[1].range.start(), "{all:?}");
    }
}

#[test]
fn kotlin_modifiers_and_labels_are_classified() {
    let text = "class K { suspend fun go() { loop@ for (i in 0..1) { break@loop } } }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    assert_eq!(class_at(text, &tokens, "suspend", 0).0, TokenType::Keyword);
    assert_eq!(
        class_at(text, &tokens, "go", 0),
        (TokenType::Method, DEFINED | modifier::ASYNC)
    );
    assert_eq!(class_at(text, &tokens, "loop@", 0).0, TokenType::Label);
}

/// BUG-0925: a Kotlin local is a `variable` at its declaration, a `val`
/// one `readonly`, whether declared alone, destructured or as a loop
/// variable (SPC-0320).
#[test]
fn kotlin_locals_are_variables_at_their_declaration() {
    let text = "fun go(xs: List<Int>) {\n  val total = 1\n  var count = 0\n  \
                val (first, second) = Pair(1, 2)\n  for (item in xs) { count += item }\n}";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    let val = DEFINED | modifier::READONLY;
    assert_eq!(
        class_at(text, &tokens, "total", 0),
        (TokenType::Variable, val)
    );
    assert_eq!(
        class_at(text, &tokens, "count", 0),
        (TokenType::Variable, DEFINED | modifier::MUTABLE)
    );
    assert_eq!(
        class_at(text, &tokens, "first", 0),
        (TokenType::Variable, val)
    );
    assert_eq!(class_at(text, &tokens, "item", 0).0, TokenType::Variable);
}

/// A library document over `text`.
fn library(language: Language, text: &str) -> SyntaxDocument {
    SyntaxDocument::Library(Arc::new(LibraryDocument {
        language,
        text: Arc::from(text),
        from_source: true,
        binary_name: "p/A".into(),
        archive: "abc".into(),
    }))
}

/// A range gets exactly the full tokens that share text with it, in a
/// workspace file and a library document, at every availability level,
/// wherever its edges fall: inside a block comment, a text block or a raw
/// string too. An empty range gets none.
#[test]
fn a_range_holds_the_full_tokens_that_share_its_text() {
    use AvailabilityLevel::*;
    let java = "package p;\n/* one\n two */\nclass A<T> {\n  static int MAX = 1;\n  String s = \"\"\"\n    \
                block\n    \"\"\";\n  @Deprecated void f(T t) { int n = MAX; n++; f(t); }\n}\n";
    let kotlin = "package p\n/* one\n two */\nclass A<T> {\n  var count = 0\n  val s = \"\"\"\n    \
                  raw $count\n    \"\"\"\n  fun f(t: T) { val n = count; count += n; f(t) }\n  \
                  fun g(a: Any) { if (a is String) \"got $a and $count\" }\n}\n";
    for level in [Lexical, OpenFilesParsed, FullyParsed, FullSemantic] {
        for (language, text) in [(Language::Java, java), (Language::Kotlin, kotlin)] {
            let mut db = TestDb::at_availability(level);
            let file = if language == Language::Java {
                db.add_java(text).0
            } else {
                db.add_kotlin(text).0
            };
            db.seal_workspace();
            for document in [SyntaxDocument::File(file), library(language, text)] {
                let full = semantic_tokens(db.db(), &document, None);
                assert_eq!(full.is_empty(), level == Lexical);
                let size = u32::from(TextSize::of(text));
                for start in 0..=size {
                    let empty = TextRange::empty(start.into());
                    assert_eq!(
                        semantic_tokens(db.db(), &document, Some(empty)),
                        [],
                        "{level:?} {empty:?} {text:?}"
                    );
                    for length in [1, 7, 40, size] {
                        let range = TextRange::new(start.into(), size.min(start + length).into());
                        let expected: Vec<SemanticToken> = full
                            .iter()
                            .filter(|t| {
                                t.range
                                    .intersect(range)
                                    .is_some_and(|shared| !shared.is_empty())
                            })
                            .copied()
                            .collect();
                        assert_eq!(
                            semantic_tokens(db.db(), &document, Some(range)),
                            expected,
                            "{level:?} {range:?} {text:?}"
                        );
                    }
                }
            }
        }
    }
}

/// A library document's nested declaration is classified when the names of
/// the declarations around it lie outside the range.
#[test]
fn a_range_reaches_a_nested_library_declaration() {
    let java = "class Outer {\n  static class Inner {\n    void go() {}\n  }\n}\n";
    let kotlin = "class Outer {\n  class Inner {\n    fun go() {}\n  }\n}\n";
    let mut db = TestDb::new();
    db.seal_workspace();
    for (language, text) in [(Language::Java, java), (Language::Kotlin, kotlin)] {
        let start = TextSize::from(u32::try_from(text.find("go").unwrap()).unwrap());
        let name = TextRange::at(start, TextSize::of("go"));
        assert_eq!(
            semantic_tokens(db.db(), &library(language, text), Some(name)),
            [SemanticToken {
                range: name,
                kind: TokenType::Method,
                modifiers: DEFINED,
            }],
            "{text:?}"
        );
    }
}

/// A destructured name is read-only unless its own declaration is a
/// `var`; a `for` loop's never takes the keyword of an unrelated
/// declaration before it.
#[test]
fn destructured_names_take_their_own_declarations_keyword() {
    let text = "fun go(m: Map<Int, Int>) {\n  var n = 0\n  for ((k, v) in m) { n += k }\n  \
                var (a, b) = Pair(1, 2)\n}";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    let val = DEFINED | modifier::READONLY;
    assert_eq!(class_at(text, &tokens, "k,", 0), (TokenType::Variable, val));
    assert_eq!(
        class_at(text, &tokens, "a,", 0),
        (TokenType::Variable, DEFINED | modifier::MUTABLE)
    );
}

/// A call of a local value names the local: bare, captured, on a receiver
/// and through `invoke`.
#[test]
fn a_call_of_a_local_value_names_the_local() {
    let text = "class S { operator fun invoke() {} }\n\
                fun f(x: String) {\n  var g = {}\n  val h = {}\n  g()\n  h()\n  \
                var block: String.() -> Unit = {}\n  x.block()\n  var s = S()\n  s()\n  \
                val o = object { fun run() = g() }\n}";
    let tokens = kotlin_tokens(text);
    let variable = TokenType::Variable;
    let mutable = modifier::MUTABLE;
    assert_eq!(class_at(text, &tokens, "g()", 0), (variable, mutable));
    assert_eq!(
        class_at(text, &tokens, "h()", 0),
        (variable, modifier::READONLY)
    );
    assert_eq!(class_at(text, &tokens, "block()", 0), (variable, mutable));
    assert_eq!(class_at(text, &tokens, "s()", 0), (variable, mutable));
    assert_eq!(class_at(text, &tokens, "g()", 1), (variable, mutable));
}

#[test]
fn a_call_of_a_local_function_is_a_function() {
    let text = "fun f() { fun go() {}\n  go() }";
    let tokens = kotlin_tokens(text);
    assert_eq!(class_at(text, &tokens, "go()", 1), (TokenType::Function, 0));
}

#[test]
fn a_smart_cast_marks_a_called_name() {
    let text = "class S { operator fun invoke() {} }\n\
                class C(val p: (() -> Unit)?, val q: Any) {\n  \
                fun f() { if (p != null) p()\n    if (this.p != null) this.p()\n    \
                if (q is () -> Unit) { q(); this.q() } }\n}\n\
                fun run(x: ((() -> Unit)?) -> Unit) {}\n\
                fun g(h: (() -> Unit)?, a: Any, t: Any) {\n  \
                run { if (it != null) it() }\n  if (h == null) return\n  \
                val o = object { fun r() = h() }\n  \
                if (a is () -> Unit) a()\n  if (t is S) t()\n}";
    let tokens = kotlin_tokens(text);
    let cast = modifier::SMART_CAST;
    for (needle, nth) in [
        ("p()", 0),
        ("p()", 1),
        ("q()", 0),
        ("q()", 1),
        ("it()", 0),
        ("h()", 0),
        ("a()", 0),
        // The first `t()` is the end of `it()`.
        ("t()", 1),
    ] {
        assert!(has(text, &tokens, needle, nth, cast), "{needle} {nth}");
    }
}

/// A captured `var` is unstable only from the closure that reassigns it, so
/// a read or a call before that closure keeps its smart cast.
#[test]
fn a_captured_var_is_marked_until_a_closure_reassigns_it() {
    let text = "fun f() {\n  var v: Any = 1\n  var g: (() -> Unit)? = {}\n  \
                if (v is String) v.length\n  if (g != null) g()\n  \
                val run = { v = 2; g = null }\n  \
                if (v is String) v.hashCode()\n  if (g != null) g.invoke()\n}";
    let tokens = kotlin_tokens(text);
    let cast = modifier::SMART_CAST;
    assert!(has(text, &tokens, "v.length", 0, cast));
    assert!(has(text, &tokens, "g()", 0, cast));
    assert!(!has(text, &tokens, "v.hashCode", 0, cast));
    assert!(!has(text, &tokens, "g.invoke", 0, cast));
}

/// A short template entry is a use of its name like any other.
#[test]
fn a_template_entry_takes_the_modifiers_of_its_use() {
    let text = "fun f(a: Any) {\n  var n = 1\n  if (a is String) \"got $a and $n\"\n}";
    let tokens = kotlin_tokens(text);
    assert_eq!(
        class_at(text, &tokens, "a and", 0),
        (
            TokenType::Parameter,
            modifier::READONLY | modifier::SMART_CAST
        )
    );
    assert_eq!(
        class_at(text, &tokens, "n\"", 0),
        (TokenType::Variable, modifier::MUTABLE)
    );
}

fn java_tokens(text: &str) -> Vec<SemanticToken> {
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    semantic_tokens(db.db(), &SyntaxDocument::File(file), None)
}

/// The `(type, modifiers)` of every token whose text is `name`.
fn every(text: &str, tokens: &[SemanticToken], name: &str) -> Vec<(TokenType, u32)> {
    tokens
        .iter()
        .filter(|t| &text[t.range] == name)
        .map(|t| (t.kind, t.modifiers))
        .collect()
}

#[test]
fn an_effectively_final_java_local_is_readonly() {
    use TokenType::{Parameter, Variable};
    use modifier::{MODIFICATION, MUTABLE, READONLY};
    let text = "class A {\n  void use(int v) {}\n  void run(int kept, int moved) {\n    \
                int n = 1; use(n);\n    for (int i = 0; i < 3; i++) use(i);\n    \
                final int f = 2; use(f);\n    int late; late = 3; use(late);\n    \
                int a = 1, b = 2; b = a;\n    moved = kept;\n  }\n}";
    let tokens = java_tokens(text);
    let readonly = |kind| vec![(kind, DEFINED | READONLY), (kind, READONLY)];
    assert_eq!(every(text, &tokens, "n"), readonly(Variable));
    assert_eq!(every(text, &tokens, "f"), readonly(Variable));
    assert_eq!(every(text, &tokens, "a"), readonly(Variable));
    assert_eq!(every(text, &tokens, "kept"), readonly(Parameter));
    assert_eq!(
        every(text, &tokens, "i"),
        [
            (Variable, DEFINED | MUTABLE),
            (Variable, MUTABLE),
            (Variable, MODIFICATION | MUTABLE),
            (Variable, MUTABLE)
        ]
    );
    assert_eq!(
        every(text, &tokens, "b"),
        [
            (Variable, DEFINED | MUTABLE),
            (Variable, MODIFICATION | MUTABLE)
        ]
    );
    assert_eq!(
        every(text, &tokens, "moved"),
        [
            (Parameter, DEFINED | MUTABLE),
            (Parameter, MODIFICATION | MUTABLE)
        ]
    );
    // Assigned once after a declaration with no value.
    assert_eq!(
        every(text, &tokens, "late"),
        [
            (Variable, DEFINED | READONLY),
            (Variable, MODIFICATION | READONLY),
            (Variable, READONLY)
        ]
    );
}

/// The tokens of a workspace file at `path` and of a library document that
/// hold the same text.
fn both(language: Language, path: &str, text: &str) -> [Vec<SemanticToken>; 2] {
    let mut db = TestDb::new();
    let file = db.add_file_at(path, text, language).0;
    db.seal_workspace();
    [SyntaxDocument::File(file), library(language, text)]
        .map(|document| semantic_tokens(db.db(), &document, None))
}

/// A declaration without a name has no token of its own, so the tokens
/// inside it stay and none overlaps another; nor does a Kotlin constructor
/// or a module take more than its name.
#[test]
fn a_token_never_spans_a_declaration() {
    for (language, path, text) in [
        (Language::Java, "A.java", "class { int x = 1; }"),
        (
            Language::Java,
            "A.java",
            "class D { void () { int y = 2; } int z; }",
        ),
        (
            Language::Java,
            "A.java",
            "enum { A } interface { } record (int x) {}",
        ),
        (
            Language::Java,
            "module-info.java",
            "@Deprecated module a.b.c { requires java.base; }",
        ),
        (
            Language::Kotlin,
            "a.kt",
            "class { val x = 1 }\nval = 1\nobject { }",
        ),
        (
            Language::Kotlin,
            "a.kt",
            "class Foo(val n: Int) { constructor(f: Foo) : this(f.n)\n constructor() : this(1) }",
        ),
    ] {
        for tokens in both(language, path, text) {
            for pair in tokens.windows(2) {
                assert!(
                    pair[0].range.end() <= pair[1].range.start(),
                    "{text:?}: {:?}",
                    classes(text, &tokens)
                );
            }
            assert!(
                tokens.iter().all(|t| !text[t.range].contains(' ')),
                "{text:?}: {:?}",
                classes(text, &tokens)
            );
        }
    }
    let text = "@Deprecated module a.b.c { requires java.base; }";
    for tokens in both(Language::Java, "module-info.java", text) {
        for name in ["a", "b", "c"] {
            assert_eq!(
                every(text, &tokens, name),
                [(TokenType::Namespace, DEFINED)]
            );
        }
        assert_eq!(every(text, &tokens, "Deprecated").len(), 1);
    }
}

/// A Java constructor is declared by the class's name, in a workspace file
/// as in a library document.
#[test]
fn a_java_constructor_declaration_is_a_method() {
    let text = "class A { A() {} @Deprecated A(int n) {} }\nrecord R(int x) { R {} }";
    for tokens in both(Language::Java, "A.java", text) {
        assert_eq!(
            every(text, &tokens, "A")[1..],
            [
                (TokenType::Method, DEFINED),
                (TokenType::Method, DEFINED | modifier::DEPRECATED)
            ]
        );
        assert_eq!(
            every(text, &tokens, "R")[1..],
            [(TokenType::Method, DEFINED)]
        );
    }
}

/// The subject a `when` declares is a local, whatever holds the `when`.
#[test]
fn a_when_subject_is_a_local_before_any_resolution() {
    let text = "class A { fun f(g: Any) = when (val x = g) { else -> 1 } }";
    let [_, tokens] = both(Language::Kotlin, "a.kt", text);
    assert_eq!(
        every(text, &tokens, "x"),
        [(TokenType::Variable, DEFINED | modifier::READONLY)]
    );
}

/// A name that names several declarations at once, as an import of
/// overloads does, takes the first of their types in the legend's order and
/// the modifiers they share, whatever order the index lists them in.
#[test]
fn a_name_of_several_declarations_has_one_class() {
    use modifier::{READONLY, STATIC};
    let mut db = TestDb::new();
    db.add_file_at(
        "q/q.kt",
        "package q\nfun twice(i: Int) = i\nfun twice(s: String) = s\nval twice = 1\n\
         class Tint\nfun Tint(i: Int) = Tint()\nval Tint: Int = 1\n\
         @Deprecated(\"\") fun old(i: Int) {}\nfun old() {}\nfun old(s: String) {}\n",
        Language::Kotlin,
    );
    db.add_file_at(
        "q/J.java",
        "package q; public class J { public static int f() { return 1; } public static int f; }",
        Language::Java,
    );
    let kotlin = "package r\nimport q.twice\nimport q.Tint\nimport q.old\n";
    let java = "package r; import static q.J.f; class U {}";
    let user = db.add_file_at("r/a.kt", kotlin, Language::Kotlin).0;
    let other = db.add_file_at("r/U.java", java, Language::Java).0;
    db.seal_workspace();
    let tokens = |file| semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    let of = |name| every(kotlin, &tokens(user), name);
    assert_eq!(of("twice"), [(TokenType::Property, STATIC | READONLY)]);
    assert_eq!(of("Tint"), [(TokenType::Class, 0)]);
    assert_eq!(of("old"), [(TokenType::Function, STATIC)]);
    assert_eq!(
        every(java, &tokens(other), "f"),
        [(TokenType::Property, STATIC)]
    );
}

/// A dotted name is a token for each of its names, so the comments and line
/// breaks between them keep their own: a module's own name, those it
/// requires and exports, a package and an import. A range request gives the
/// same tokens.
#[test]
fn a_dotted_name_is_a_token_for_each_name() {
    let module = "open module a /* c1 */ . b // c2\n . c {\n  \
                  requires transitive d /* c3 */ . e;\n  \
                  exports p. /* c4 */ q to f\n. g;\n  \
                  provides p.q /* c5 */ .S with p. /** c6 */ q.T;\n}\n";
    let java = "package a /* c1 */ .\nb;\nimport java /* c2 */ . util // c3\n . List;\n\
                class A { java . /* c4 */ util . List<A> l; }\n";
    let kotlin = "package a . /* c1 */ b\nimport kotlin /* c2 */ . collections . List\n\
                  class A(val l: kotlin . /* c3 */ collections . List<A>)\n";
    for (language, path, text, comments) in [
        (Language::Java, "module-info.java", module, 6),
        (Language::Java, "A.java", java, 4),
        (Language::Kotlin, "A.kt", kotlin, 3),
    ] {
        for tokens in both(language, path, text) {
            let found = classes(text, &tokens);
            let kept = |t: &&SemanticToken| t.kind == TokenType::Comment;
            assert_eq!(tokens.iter().filter(kept).count(), comments, "{found:?}");
            for (name, kind, _) in &found {
                let whole = *kind == TokenType::Comment || !name.contains(['.', ' ', '\n']);
                assert!(whole, "{name:?} of {found:?}");
            }
        }
    }
    let mut db = TestDb::new();
    let file = db.add_file_at("module-info.java", module, Language::Java).0;
    db.seal_workspace();
    let document = SyntaxDocument::File(file);
    let all = semantic_tokens(db.db(), &document, None);
    for name in ["a /*", "b //", "c {"] {
        assert_eq!(
            class_at(module, &all, name, 0),
            (TokenType::Namespace, DEFINED)
        );
    }
    for start in 0..module.len() as u32 {
        for length in [1, 9] {
            let end = (start + length).min(module.len() as u32);
            let within = TextRange::new(start.into(), end.into());
            let expected: Vec<_> = all
                .iter()
                .filter(|t| {
                    within
                        .intersect(t.range)
                        .is_some_and(|both| !both.is_empty())
                })
                .copied()
                .collect();
            let found = semantic_tokens(db.db(), &document, Some(within));
            assert_eq!(found, expected, "{within:?}");
        }
    }
}
