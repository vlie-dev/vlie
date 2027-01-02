// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How much a diet parse reads of the bodies it skips.
//!
//! A binary of its own, because it reads a process-wide work counter that any
//! parse in another test changes.

use vlie_test_support as _;

use parking_lot::Mutex;
use vlie_parse_queries::{ParseMode, parse_java, parse_kotlin};
use vlie_syntax::counters;

/// Held by each test while it reads the counter.
static COUNTERS: Mutex<()> = Mutex::new(());

/// How many events of the parser `parse` takes back.
fn discarded_by(parse: impl FnOnce()) -> u64 {
    let before = counters::EVENTS_DISCARDED.get();
    parse();
    counters::EVENTS_DISCARDED.get() - before
}

/// A diet parse finds the end of a well-formed body by its brackets and builds
/// nothing inside it.
#[test]
fn diet_parse_skips_a_closed_body_without_parsing_it() {
    let _counters = COUNTERS.lock();
    let java = [
        "C() { this(1, new int[] {1, 2}); }",
        "static { X = new HashMap<>() {{ put(\"a\", 1); }}; }",
        "void f() { l: for (int i = 0, j = 1; i < 3; i++) { if (i == j) continue l; else break; } }",
        "void f() { try (var in = open(); var out = f(a -> { return a; })) { use(in, out); }
            catch (A | B e) { throw e; } finally { done(); } }",
        "void f() { synchronized (this) { do { i--; } while (i > 0); } }",
        "void f() { record P(@A int x) implements I { P { } } }",
        "void f() { @A({\"a\", \"b\"}) int x = 1; }",
        "void f() { enum E { A(1) { void n() { } }, B; int k = f(1) + 2; } }",
        "void f() { @A(x = 1) final class L<T extends N> extends S<T> { private int y = (int) 1; } }",
        "int f() { return switch (o) { case String s when s.isEmpty() -> 1; default -> 2; }; }",
        "int f() { return switch (o) { case P(int x) -> { yield x; }
            case null, default -> throw new E(() -> { }); }; }",
    ];
    for member in java {
        let source = format!("class C {{ {member} }}");
        assert!(
            parse_java(&source, ParseMode::Full).errors().is_empty(),
            "{member}"
        );
        let discarded = discarded_by(|| drop(parse_java(&source, ParseMode::Diet)));
        assert_eq!(discarded, 0, "{member}");
    }

    let kotlin = [
        "init { require(a) { \"no ${a.b { it }}\" } }",
        "val p = if (a) \"x\" else listOf<Int>(1, 2).map { it + 1 }.first() ?: y as String",
        "val p get() = when (x) { is A -> { 1 } in b, !in c -> 2 else -> 3 }",
        "val p = object : Base<Int>(1), I { override fun f() { } }",
        "fun f() = scope.launch(a, b = 1) { delay(1) } to 2",
        "fun f() { for ((a, b) in map) { if (a > b) continue else break } }",
        "fun f() { l@ for (i in 1..2) { continue@l } }",
        "fun f() { for (i in x) { if (a * b > c) continue else break } }",
        "fun f() { try { f(*xs) } catch (e: E) { throw e } finally { done() } }",
        "fun f() { do { i-- } while (i > 0) }",
        "fun f() { val g: (Int) -> Unit = { n: Int -> print(n) } }",
        "fun f() { class L(private val a: Int, val b: I) : S<Int>(a), I by b { } }",
        "fun f() { when (val n = o) { is String -> n.length; else -> { } } }",
    ];
    for member in kotlin {
        let source = format!("class C {{ {member} }}");
        assert!(
            parse_kotlin(&source, ParseMode::Full).errors().is_empty(),
            "{member}"
        );
        let discarded = discarded_by(|| drop(parse_kotlin(&source, ParseMode::Diet)));
        assert_eq!(discarded, 0, "{member}");
    }
}

/// Each broken body is read in full once, whatever stands around it, so the
/// work of a diet parse grows as the file does.
#[test]
fn diet_parse_reads_broken_bodies_in_linear_work() {
    let _counters = COUNTERS.lock();
    type Parse = fn(&str);
    let java: Parse = |source| drop(parse_java(source, ParseMode::Diet));
    let kotlin: Parse = |source| drop(parse_kotlin(source, ParseMode::Diet));
    let cases: &[(Parse, &str)] = &[
        (java, "void f() { switch (a b) { case 1: } }\n"),
        (java, "void f() { switch }\n"),
        (java, "class A { void f() { catch } }\n"),
        (java, "void f() { g(x {\n"),
        (java, "void f()\n g(); }\n"),
        (kotlin, "fun f() { g(> { } }\n"),
        (kotlin, "fun f() { g(x {\n"),
        (kotlin, "val a = f(\n"),
        (kotlin, "val a = try { 1\n"),
        (kotlin, "class A { val a = (b c) }\n"),
        (kotlin, "fun f() = @A { }\n"),
    ];
    for (parse, member) in cases {
        let [once, twice] = [200, 400].map(|n| discarded_by(|| parse(&member.repeat(n))));
        assert!(once > 0, "{member:?} is read in full");
        assert!(
            twice <= 2 * once + 64,
            "{member:?}: {once} events, then {twice}"
        );
    }
}

/// A selector named like a soft modifier remains a selector before the
/// declaration on the next line. Neither this rule nor an ordinary body
/// in the counting fixture requires a speculative full parse.
#[test]
fn diet_parse_skips_the_counting_fixture_body_shapes() {
    let _counters = COUNTERS.lock();
    let source = "class C { fun f() = producer.value\n fun g() = producer?.context }";
    assert_eq!(
        discarded_by(|| drop(parse_kotlin(source, ParseMode::Diet))),
        0
    );
    let java = include_str!("../../../counting/shapes/Shapes.java");
    let kotlin = include_str!("../../../counting/shapes/pipeline.kt");
    assert_eq!(
        discarded_by(|| drop(parse_java(java, ParseMode::Diet))),
        0,
        "Java fixture"
    );
    assert_eq!(
        discarded_by(|| drop(parse_kotlin(kotlin, ParseMode::Diet))),
        0,
        "Kotlin fixture"
    );
}
