// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Step sequences whose effect crosses files.

use vlie_diagnostics::DiagnosticKind as Kind;

use super::{State, Step, assert_incremental_matches_fresh};

/// Assert the diagnostics of `path`, each by its kind and the source it spans.
#[track_caller]
fn assert_diagnostics(state: &State, path: &str, expected: &[(Kind, &str)]) {
    let observed = &state[path];
    let found: Vec<(Kind, &str)> = observed
        .diagnostics
        .iter()
        .map(|d| {
            (
                d.kind,
                &observed.text[std::ops::Range::<usize>::from(d.range)],
            )
        })
        .collect();
    assert_eq!(found, expected, "{path}: {:#?}", observed.diagnostics);
}

#[track_caller]
fn assert_clean(state: &State, path: &str) {
    assert_diagnostics(state, path, &[]);
}

/// `Leaf`'s members come through `Mid`'s `extends` clause, which `Leaf`'s own
/// text never mentions.
#[test]
fn java_supertype_edit_reaches_a_subtype_in_another_file() {
    let (mid, leaf, user) = ("src/Mid.java", "src/Leaf.java", "src/User.java");
    let states = assert_incremental_matches_fresh(
        "java supertype",
        &[
            (
                "src/Base.java",
                "package p; class Base { int value() { return 1; } }",
            ),
            ("src/Other.java", "package p; class Other {}"),
            (mid, "package p; class Mid extends Base {}"),
            (
                leaf,
                "package p; class Leaf { static class Inner extends Mid {} }",
            ),
            (
                user,
                "package p; class User { int f(Leaf.Inner l) { return l.value(); } }",
            ),
        ],
        &[
            Step::Edit(mid, "package p; class Mid extends Other {}"),
            Step::Edit(mid, "package p; class Mid extends Base {}"),
        ],
    );
    assert_clean(&states[0], user);
    assert_diagnostics(&states[1], user, &[(Kind::UnresolvedMethod, "l.value()")]);
    let supers = &states[1][leaf].queries;
    assert!(
        supers
            .iter()
            .any(|s| s.starts_with("supers p.Leaf.Inner ") && s.contains("Other@")),
        "{supers:#?}"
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
    assert_diagnostics(&states[1], main, &[(Kind::TypeMismatch, "g.count()")]);
    assert_diagnostics(&states[2], main, &[(Kind::UnresolvedMethod, "g.count()")]);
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
    assert_diagnostics(&states[1], main, &[(Kind::KTypeMismatch, "c.count()")]);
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
    for (user, no_type, no_member) in [
        (java, Kind::UnresolvedName, Kind::UnresolvedMethod),
        (
            kotlin,
            Kind::KUnresolvedReference,
            Kind::KUnresolvedReference,
        ),
    ] {
        assert_clean(&states[0], user);
        assert_diagnostics(&states[1], user, &[(no_type, "Helper")]);
        assert_clean(&states[2], user);
        assert_diagnostics(&states[3], user, &[(no_type, "Helper")]);
        assert_diagnostics(&states[4], user, &[(no_member, "Helper.one()")]);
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
    assert_diagnostics(&states[1], java, &[(Kind::UnresolvedMethod, "s.area()")]);
    assert_diagnostics(
        &states[1],
        kotlin,
        &[(Kind::KUnresolvedReference, "s.area()")],
    );
    assert_clean(&states[2], java);
    assert_clean(&states[3], kotlin);
    assert_diagnostics(&states[5], java, &[(Kind::UnresolvedTypeRef, "Shape")]);
    assert_diagnostics(&states[5], kotlin, &[(Kind::KUnresolvedTypeRef, "Shape")]);
    assert_clean(&states[6], java);
    assert_clean(&states[7], kotlin);
}

/// The overriding method's error points at the overridden name in another
/// file, so an edit that only moves that name changes nothing else about it.
#[test]
fn moved_overridden_method_updates_the_related_location() {
    let (base, sub) = ("src/Base.java", "src/Sub.java");
    let states = assert_incremental_matches_fresh(
        "moved override",
        &[
            (base, "public class Base { public void run() {} }"),
            (sub, "class Sub extends Base { void run() {} }"),
        ],
        &[Step::Edit(
            base,
            "public class Base {\n\n    public void run() {} }",
        )],
    );
    let [before, after] = [&states[0], &states[1]].map(|state| {
        assert_diagnostics(state, sub, &[(Kind::OverrideWeakerAccess, "run")]);
        state[sub].diagnostics[0].clone()
    });
    assert_eq!(
        (before.kind, before.range, &before.args),
        (after.kind, after.range, &after.args)
    );
    let related = |d: &vlie_diagnostics::Diagnostic| {
        let context = d.context.as_ref().expect("a related location");
        context.related[0].range
    };
    assert_ne!(related(&before), related(&after));
}
