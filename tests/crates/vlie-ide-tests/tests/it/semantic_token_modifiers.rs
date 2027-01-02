// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Every token type and modifier of the legend over Java, Kotlin and
//! `.kts` fixtures (SPC-0320), read through the public service.

use rowan::{TextRange, TextSize};
use vlie_ide_semantic_tokens::{SemanticToken, TOKEN_MODIFIERS, TOKEN_TYPES, semantic_tokens};
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_salsa::{AvailabilityLevel, SourceFile};
use vlie_test_mocks::TestDb;

const JAVA: &str = r#"package p;

/** Doc. */
public class Box<T> {
    public static final int MAX = 1;
    public String name;
    @Deprecated public void old() {}
    public static @Deprecated void gone() {}
    abstract static class Shape { abstract int area(); }
    native void call();
    interface Named { String getName(); default int size() { return 0; } }
    enum Color { RED }
    void run(T item, int kept, int moved) {
        int fixed = kept;
        int counted = 0;
        counted++;
        moved = counted + MAX + fixed;
        old();
        gone();
        outer: for (;;) { break outer; }
    }
    static final int FIRST = 1, SECOND = 2;
    @Deprecated static class Retired { Retired() {} }
    @Deprecated static class Bare {}
    Object retire() { new Retired(); new Bare(); return SECOND; }
}
"#;

const JAVA_HELPER: &str = r#"package q;
public class Source {
    public Source self() { return this; }
    public Source other;
}
"#;

const KOTLIN: &str = r#"package p

import q.Source

@Deprecated("") class Old
var counter = 0
val constant = 1
val String.shout: String get() = this
fun String.greet(): String = this
suspend fun pause() {}

interface Shape {
    val area: Int
    fun draw()
    fun name(): String = ""
}

abstract class Base { abstract fun go() }

expect fun platform(): Int

class Vec(var x: Int, val y: Int) {
    operator fun plus(o: Vec) = o
    operator fun get(i: Int) = i
    operator fun set(i: Int, v: Int) {}
    operator fun contains(o: Vec) = true
    operator fun invoke() = 1
    operator fun rangeTo(o: Vec) = o
    operator fun plusAssign(o: Vec) {}
}

fun find(): Vec? = null

suspend fun wait() { pause() }

fun use(a: Vec, maybe: String?, any: Any, source: Source, old: Old?) {
    var total = a + a
    a[0]
    a[1] = 2
    a in a
    a()
    a..a
    a += a
    total = total + a
    "x".greet()
    "x".shout
    counter += constant
    maybe?.greet()
    maybe
    if (maybe != null) maybe
    if (any is String) any
    val held = source.self()
    held
    source.other
    find()
    find()?.x
    val vec = Vec(1, 2)
    vec.x
    for (item in listOf()) item
    fun String.local() {}
}
typealias Name = Int
fun alias(n: Name) = Old()
@Suppress(expect) fun real() {}
@Ann(abstract) lateinit var late: String
@Suppress(suspend) fun calm() {}
class Cell {
    @Deprecated("") operator fun get(i: Int) = i
    operator fun set(i: Int, v: Int) {}
}
fun bump(cell: Cell) { cell[0] += 1 }
"#;

const SCRIPT: &str = r#"fun work(a: Any, b: String?) {
    var count = 0
    count += 1
    if (a is String) a.length
    b?.length
}
class Holder(var x: Int) { fun go() = x }
var top = 1
val fixed = 2
fun Int.twice() = this * 2
top = fixed.twice()
fun read() = top + fixed + 1.twice()
class User { fun all() = top }
"#;

struct Fixture {
    db: TestDb,
    file: SourceFile,
    text: &'static str,
}

impl Fixture {
    fn new(path: &str, text: &'static str, language: vlie_salsa::Language) -> Self {
        let mut db = TestDb::new();
        let file = db.add_file_at(path, text, language).0;
        db.add_file_at("q/Source.java", JAVA_HELPER, vlie_salsa::Language::Java);
        db.seal_workspace();
        Fixture { db, file, text }
    }

    fn tokens(&self, within: Option<TextRange>) -> Vec<SemanticToken> {
        semantic_tokens(self.db.db(), &SyntaxDocument::File(self.file), within)
    }

    /// The type and modifier names of the token that starts at the `nth`
    /// match of `needle`.
    #[track_caller]
    fn at(&self, needle: &str, nth: usize) -> String {
        let start = self
            .text
            .match_indices(needle)
            .nth(nth)
            .expect("the needle")
            .0;
        let start = TextSize::from(u32::try_from(start).expect("a short fixture"));
        let tokens = self.tokens(None);
        let Some(token) = tokens.iter().find(|t| t.range.start() == start) else {
            return "none".to_owned();
        };
        let mut out = vec![TOKEN_TYPES[token.kind as usize]];
        out.extend(
            TOKEN_MODIFIERS
                .iter()
                .enumerate()
                .filter(|(bit, _)| token.modifiers & (1 << bit) != 0)
                .map(|(_, name)| *name),
        );
        out.join(" ")
    }
}

#[track_caller]
fn check(fixture: &Fixture, expected: &[(&str, usize, &str)]) {
    let mismatched: Vec<String> = expected
        .iter()
        .filter(|(needle, nth, classes)| fixture.at(needle, *nth) != *classes)
        .map(|(needle, nth, classes)| {
            format!(
                "{needle:?} #{nth}: {:?}, not {classes:?}",
                fixture.at(needle, *nth)
            )
        })
        .collect();
    assert!(mismatched.is_empty(), "{}", mismatched.join("\n"));
}

fn java() -> Fixture {
    Fixture::new("p/Box.java", JAVA, vlie_salsa::Language::Java)
}

fn kotlin() -> Fixture {
    Fixture::new("p/use.kt", KOTLIN, vlie_salsa::Language::Kotlin)
}

fn script() -> Fixture {
    Fixture::new("p/build.kts", SCRIPT, vlie_salsa::Language::KotlinScript)
}

#[test]
fn java_declarations_and_uses_carry_their_modifiers() {
    check(
        &java(),
        &[
            ("p", 1, "namespace"),
            ("Box", 0, "class declaration definition"),
            ("T", 0, "typeParameter declaration definition"),
            ("MAX", 0, "property declaration definition readonly static"),
            ("name", 0, "property declaration definition"),
            ("@", 0, "decorator"),
            ("Deprecated", 0, "decorator"),
            ("old", 0, "method declaration definition deprecated"),
            ("@", 1, "decorator"),
            ("Deprecated", 1, "decorator"),
            ("gone", 0, "method declaration definition static deprecated"),
            ("Shape", 0, "class declaration definition abstract"),
            ("area", 0, "method declaration abstract"),
            ("call", 0, "method declaration"),
            ("Named", 0, "interface declaration definition"),
            ("getName", 0, "method declaration abstract"),
            ("size", 0, "method declaration definition"),
            ("Color", 0, "enum declaration definition"),
            (
                "RED",
                0,
                "enumMember declaration definition readonly static",
            ),
            ("run", 0, "method declaration definition"),
            ("T", 1, "typeParameter"),
            ("item", 0, "parameter declaration definition readonly"),
            ("kept", 0, "parameter declaration definition readonly"),
            ("moved", 0, "parameter declaration definition mutable"),
            ("fixed", 0, "variable declaration definition readonly"),
            ("kept", 1, "parameter readonly"),
            ("counted", 0, "variable declaration definition mutable"),
            ("counted", 1, "variable modification mutable"),
            ("moved", 1, "parameter modification mutable"),
            ("counted", 2, "variable mutable"),
            ("MAX", 1, "property readonly static"),
            ("fixed", 1, "variable readonly"),
            ("old", 1, "method deprecated"),
            ("gone", 1, "method static deprecated"),
            ("outer", 0, "label"),
            ("outer", 1, "label"),
            (
                "FIRST",
                0,
                "property declaration definition readonly static",
            ),
            (
                "SECOND",
                0,
                "property declaration definition readonly static",
            ),
            ("Retired", 2, "class deprecated"),
            ("Bare", 1, "class deprecated"),
            ("SECOND", 1, "property readonly static"),
        ],
    );
}

#[test]
fn kotlin_declarations_and_uses_carry_their_modifiers() {
    check(
        &kotlin(),
        &[
            ("p", 1, "namespace"),
            ("q", 0, "namespace"),
            ("Source", 0, "class"),
            ("@", 0, "decorator"),
            ("Deprecated", 0, "decorator"),
            ("Old", 0, "class declaration definition deprecated"),
            (
                "counter",
                0,
                "property declaration definition static mutable",
            ),
            (
                "constant",
                0,
                "property declaration definition readonly static",
            ),
            ("String", 0, "class defaultLibrary"),
            (
                "shout",
                0,
                "property declaration definition readonly static extension",
            ),
            ("String", 1, "class defaultLibrary"),
            ("String", 2, "class defaultLibrary"),
            (
                "greet",
                0,
                "function declaration definition static extension",
            ),
            ("String", 3, "class defaultLibrary"),
            ("pause", 0, "function declaration definition static async"),
            ("Shape", 0, "interface declaration definition"),
            ("area", 0, "property declaration readonly"),
            ("Int", 0, "class defaultLibrary"),
            ("draw", 0, "method declaration abstract"),
            ("name", 0, "method declaration definition"),
            ("String", 4, "class defaultLibrary"),
            ("Base", 0, "class declaration definition abstract"),
            ("go", 0, "method declaration abstract"),
            ("platform", 0, "function declaration static"),
            ("Int", 1, "class defaultLibrary"),
            ("Vec", 0, "class declaration definition"),
            ("x", 1, "property declaration definition mutable"),
            ("Int", 2, "class defaultLibrary"),
            ("y", 0, "property declaration definition readonly"),
            ("Int", 3, "class defaultLibrary"),
            ("plus", 0, "method declaration definition"),
            ("o", 9, "parameter declaration definition readonly"),
            ("Vec", 1, "class"),
            ("o", 10, "parameter readonly"),
            ("get", 1, "method declaration definition"),
            ("i", 9, "parameter declaration definition readonly"),
            ("Int", 4, "class defaultLibrary"),
            ("i", 10, "parameter readonly"),
            ("set", 0, "method declaration definition"),
            ("i", 11, "parameter declaration definition readonly"),
            ("Int", 5, "class defaultLibrary"),
            ("v", 6, "parameter declaration definition readonly"),
            ("Int", 6, "class defaultLibrary"),
            ("contains", 0, "method declaration definition"),
            ("o", 18, "parameter declaration definition readonly"),
            ("Vec", 2, "class"),
            ("invoke", 0, "method declaration definition"),
            ("rangeTo", 0, "method declaration definition"),
            ("o", 25, "parameter declaration definition readonly"),
            ("Vec", 3, "class"),
            ("o", 26, "parameter readonly"),
            ("plusAssign", 0, "method declaration definition"),
            ("o", 29, "parameter declaration definition readonly"),
            ("Vec", 4, "class"),
            ("find", 0, "function declaration definition static"),
            ("Vec", 5, "class"),
            ("wait", 0, "function declaration definition static async"),
            ("pause", 1, "function static async"),
            ("use", 2, "function declaration definition static"),
            ("a", 37, "parameter declaration definition readonly"),
            ("Vec", 6, "class"),
            ("maybe", 0, "parameter declaration definition readonly"),
            ("String", 5, "class defaultLibrary"),
            ("any", 0, "parameter declaration definition readonly"),
            ("Any", 0, "class defaultLibrary"),
            ("source", 0, "parameter declaration definition readonly"),
            ("Source", 1, "class"),
            ("old", 0, "parameter declaration definition readonly"),
            ("Old", 1, "class deprecated"),
            ("total", 0, "variable declaration definition mutable"),
            ("a", 42, "parameter readonly"),
            ("+", 0, "operator"),
            ("a", 43, "parameter readonly"),
            ("a", 44, "parameter readonly"),
            ("[", 0, "operator"),
            ("]", 0, "operator"),
            ("a", 45, "parameter readonly"),
            ("[", 1, "operator"),
            ("]", 1, "operator"),
            ("a", 46, "parameter readonly"),
            ("in", 10, "operator"),
            ("a", 47, "parameter readonly"),
            ("a", 48, "parameter readonly"),
            ("(", 20, "operator"),
            (")", 20, "operator"),
            ("a", 49, "parameter readonly"),
            ("..", 0, "operator"),
            ("a", 50, "parameter readonly"),
            ("a", 51, "parameter readonly modification"),
            ("+=", 0, "operator"),
            ("a", 52, "parameter readonly"),
            ("total", 1, "variable modification mutable"),
            ("total", 2, "variable mutable"),
            ("+", 2, "operator"),
            ("a", 55, "parameter readonly"),
            ("greet", 1, "function static extension"),
            ("counter", 1, "property static modification mutable"),
            ("constant", 1, "property readonly static"),
            ("maybe", 1, "parameter readonly nullable"),
            ("greet", 2, "function static extension"),
            ("maybe", 2, "parameter readonly nullable"),
            ("maybe", 3, "parameter readonly nullable"),
            ("maybe", 4, "parameter readonly smartCast"),
            ("any", 1, "parameter readonly"),
            ("String", 6, "class defaultLibrary"),
            ("any", 2, "parameter readonly smartCast"),
            ("held", 0, "variable declaration definition readonly"),
            ("source", 1, "parameter readonly"),
            ("self", 0, "method platformType"),
            ("held", 1, "variable readonly platformType"),
            ("source", 2, "parameter readonly"),
            ("other", 0, "property platformType"),
            ("find", 1, "function static nullable"),
            ("find", 2, "function static nullable"),
            ("x", 4, "property mutable"),
            ("vec", 0, "variable declaration definition readonly"),
            ("Vec", 7, "class"),
            ("vec", 1, "variable readonly"),
            ("x", 5, "property mutable"),
            ("item", 0, "variable declaration definition readonly"),
            ("item", 1, "variable readonly"),
            ("String", 7, "class defaultLibrary"),
            ("local", 0, "function declaration definition extension"),
            ("Name", 0, "type declaration definition"),
            ("Name", 1, "type"),
            ("Old", 2, "class deprecated"),
            ("real", 0, "function declaration definition static"),
            ("late", 1, "property declaration definition static mutable"),
            ("calm", 0, "function declaration definition static"),
            ("[0] +=", 0, "operator deprecated"),
        ],
    );
}

#[test]
fn script_declarations_and_uses_carry_their_modifiers() {
    check(
        &script(),
        &[
            ("work", 0, "function declaration definition"),
            ("a", 0, "parameter declaration definition readonly"),
            ("Any", 0, "class defaultLibrary"),
            ("b", 0, "parameter declaration definition readonly"),
            ("String", 0, "class defaultLibrary"),
            ("count", 0, "variable declaration definition mutable"),
            ("count", 1, "variable modification mutable"),
            ("a", 2, "parameter readonly"),
            ("String", 1, "class defaultLibrary"),
            ("a", 3, "parameter readonly smartCast"),
            ("b", 1, "parameter readonly nullable"),
            ("Holder", 0, "class declaration definition"),
            ("x", 0, "property declaration definition mutable"),
            ("Int", 0, "class defaultLibrary"),
            ("go", 0, "method declaration definition"),
            ("x", 1, "property mutable"),
            ("top", 0, "property declaration definition mutable"),
            ("fixed", 0, "property declaration definition readonly"),
            ("Int", 1, "class defaultLibrary"),
            ("twice", 0, "function declaration definition extension"),
            ("read", 0, "function declaration definition"),
            ("User", 0, "class declaration definition"),
            ("all", 0, "method declaration definition"),
        ],
    );
}

/// A range holds exactly the full tokens that share text with it, at every
/// availability level the fixtures' classes differ at.
#[test]
fn a_range_holds_the_full_tokens_of_every_fixture() {
    for mut fixture in [java(), kotlin(), script()] {
        for level in [
            AvailabilityLevel::OpenFilesParsed,
            AvailabilityLevel::FullyParsed,
            AvailabilityLevel::FullSemantic,
        ] {
            fixture.db.set_availability(level);
            let full = fixture.tokens(None);
            let size = u32::from(TextSize::of(fixture.text));
            for start in (0..size).step_by(3) {
                for length in [1, 5, 60] {
                    let range = TextRange::new(start.into(), size.min(start + length).into());
                    let expected: Vec<SemanticToken> = full
                        .iter()
                        .filter(|t| t.range.intersect(range).is_some_and(|s| !s.is_empty()))
                        .copied()
                        .collect();
                    assert_eq!(fixture.tokens(Some(range)), expected, "{level:?} {range:?}");
                }
            }
        }
    }
}
