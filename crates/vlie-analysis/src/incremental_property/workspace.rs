// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Step sequences whose effect crosses files.

use super::{State, Step, assert_incremental_matches_fresh};

/// The messages of the diagnostics of `path`.
fn diagnostics<'s>(state: &'s State, path: &str) -> Vec<&'s str> {
    state[path]
        .iter()
        .filter(|line| line.starts_with("diag "))
        .map(String::as_str)
        .collect()
}

#[track_caller]
fn assert_clean(state: &State, path: &str) {
    let found = diagnostics(state, path);
    assert!(found.is_empty(), "{path}: {found:#?}");
}

#[track_caller]
fn assert_reports(state: &State, path: &str, name: &str) {
    let found = diagnostics(state, path);
    assert!(
        found.iter().any(|line| line.contains(name)),
        "{path} reports nothing about {name}: {found:#?}"
    );
}

/// `Leaf`'s members come through `Mid`'s `extends` clause, which `Leaf`'s own
/// text never mentions.
#[test]
fn java_supertype_edit_reaches_a_subtype_in_another_file() {
    let (mid, leaf, user) = ("src/Mid.java", "src/Leaf.java", "src/User.java");
    let states = assert_incremental_matches_fresh(
        "java supertype",
        &[
            ("src/Base.java", "class Base { int value() { return 1; } }"),
            ("src/Other.java", "class Other {}"),
            (mid, "class Mid extends Base {}"),
            (leaf, "class Leaf extends Mid {}"),
            (user, "class User { int f(Leaf l) { return l.value(); } }"),
        ],
        &[
            Step::Edit(mid, "class Mid extends Other {}"),
            Step::Edit(mid, "class Mid extends Base {}"),
        ],
    );
    assert_clean(&states[0], user);
    assert_reports(&states[1], user, "value");
    assert!(
        states[1][leaf]
            .iter()
            .any(|s| s.starts_with("supers Leaf:") && s.contains("Other@")),
        "{:#?}",
        states[1][leaf]
    );
    assert_clean(&states[2], user);
}

#[test]
fn kotlin_declaration_edit_reaches_its_java_use() {
    let (greeter, main) = ("src/Greeter.kt", "src/Main.java");
    let original = "class Greeter { fun count(): Int = 1 }";
    let states = assert_incremental_matches_fresh(
        "kotlin used from java",
        &[
            (greeter, original),
            (
                main,
                "class Main { int f(Greeter g) { return g.count(); } }",
            ),
        ],
        &[
            Step::Edit(greeter, "class Greeter { fun count(): Boolean = true }"),
            Step::Edit(greeter, "class Greeter { fun total(): Int = 1 }"),
            Step::Edit(greeter, original),
        ],
    );
    assert_clean(&states[0], main);
    assert_reports(&states[1], main, "boolean");
    assert_reports(&states[2], main, "count");
    assert_clean(&states[3], main);
}

#[test]
fn java_declaration_edit_reaches_its_kotlin_use() {
    let (counter, main) = ("src/Counter.java", "src/Main.kt");
    let states = assert_incremental_matches_fresh(
        "java used from kotlin",
        &[
            (
                counter,
                "public class Counter { public int count() { return 1; } }",
            ),
            (main, "fun f(c: Counter) { val n: Int = c.count() }"),
        ],
        &[Step::Edit(
            counter,
            "public class Counter { public boolean count() { return true; } }",
        )],
    );
    assert_clean(&states[0], main);
    assert_reports(&states[1], main, "Boolean");
}

#[test]
fn deleted_file_is_recreated() {
    let (helper, java, kotlin) = ("src/Helper.java", "src/Main.java", "src/Use.kt");
    let original = "public class Helper { public static int one() { return 1; } }";
    let states = assert_incremental_matches_fresh(
        "delete and re-create",
        &[
            (helper, original),
            (java, "class Main { int f() { return Helper.one(); } }"),
            (kotlin, "fun g(): Int = Helper.one()"),
        ],
        &[
            Step::Delete(helper),
            Step::Create(helper, original),
            Step::Delete(helper),
            Step::Create(
                helper,
                "public class Helper { public static int two() { return 2; } }",
            ),
        ],
    );
    for user in [java, kotlin] {
        assert_clean(&states[0], user);
        assert_reports(&states[1], user, "Helper");
        assert_clean(&states[2], user);
        assert_reports(&states[3], user, "Helper");
        assert_reports(&states[4], user, "one");
    }
}

/// A method is renamed, then its class together with the file, and each use
/// follows one step later.
#[test]
fn used_declaration_is_renamed() {
    let (old, new) = ("src/Shape.java", "src/Figure.java");
    let (java, kotlin) = ("src/Main.java", "src/Use.kt");
    let states = assert_incremental_matches_fresh(
        "rename",
        &[
            (
                old,
                "public class Shape { public int area() { return 1; } }",
            ),
            (java, "class Main { int f(Shape s) { return s.area(); } }"),
            (kotlin, "fun g(s: Shape): Int = s.area()"),
        ],
        &[
            Step::Edit(
                old,
                "public class Shape { public int size() { return 1; } }",
            ),
            Step::Edit(java, "class Main { int f(Shape s) { return s.size(); } }"),
            Step::Edit(kotlin, "fun g(s: Shape): Int = s.size()"),
            Step::Delete(old),
            Step::Create(
                new,
                "public class Figure { public int size() { return 1; } }",
            ),
            Step::Edit(java, "class Main { int f(Figure s) { return s.size(); } }"),
            Step::Edit(kotlin, "fun g(s: Figure): Int = s.size()"),
        ],
    );
    assert_reports(&states[1], java, "area");
    assert_reports(&states[1], kotlin, "area");
    assert_clean(&states[2], java);
    assert_clean(&states[3], kotlin);
    assert_reports(&states[5], java, "Shape");
    assert_reports(&states[5], kotlin, "Shape");
    assert_clean(&states[6], java);
    assert_clean(&states[7], kotlin);
}
