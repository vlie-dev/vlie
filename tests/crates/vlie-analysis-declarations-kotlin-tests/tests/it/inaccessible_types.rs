// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A written type that its visibility hides from the place that writes it, by
//! kotlinc's `INVISIBLE_REFERENCE`.

use vlie_analysis_declarations_kotlin::semantic::visibility::KotlinInaccessibleTypeCheck;
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::TestDb;

use crate::marked::{Expected, Fixture, reports_of};

fn fixture() -> Fixture {
    Fixture::new(|| Box::new(KotlinInaccessibleTypeCheck))
}

/// Assert that each source reports its marked names as hidden by `visibility`.
#[track_caller]
fn hidden(fixture: &Fixture, visibility: &str, sources: &[&str]) {
    for source in sources {
        let args: Vec<[&str; 2]> = source
            .split('«')
            .skip(1)
            .map(|rest| [rest.split('»').next().unwrap_or_default(), visibility])
            .collect();
        let expected: Vec<Expected<'_>> = args
            .iter()
            .map(|args| (DiagnosticKind::KInaccessibleType, &args[..]))
            .collect();
        fixture.reports(source, &expected);
    }
}

/// A private nested class is for the class that declares it, and everything
/// written inside that class.
#[test]
fn a_private_nested_class_is_hidden_outside_its_class() {
    hidden(
        &fixture(),
        "private",
        &[
            "class C { private class P }\nfun f(x: C.«P») {}",
            "class C { private class P\n fun f(x: P) {} }",
            "class C { private class P\n fun f(x: C.P) {} }",
            "class C { private class P\n class D { fun f(x: P) {} } }",
            "class C { private class P\n companion object { val x: P? = null } }",
            "class C { private class P\n fun f() = object { val x: P? = null } }",
            "class C { private class P { val x: P? = null } }",
            "class C(x: P) { private class P }",
            "class C { companion object { private class P }\n fun f(x: P) {} }",
            "class C { companion object { private class P }\n class D { fun f(x: P) {} } }",
            "class C { companion object { private class P } }\nfun f(x: C.Companion.«P») {}",
            "class C { object O { private class P }\n fun f(x: O.«P») {} }",
            "class C { companion object { class N { private class P } }\n fun f(x: N.«P») {} }",
            "object O { private class P }\nval x: O.«P»? = null",
            "class C { private interface P }\nclass D : C.«P»",
            "class C { private class P }\nfun f(x: Any) = x is C.«P»",
            "class C { private class P }\nfun f(x: List<C.«P»>) {}",
            "class C { private class P }\nprivate typealias A = C.«P»",
            "class C { private enum class P { A } }\nclass D { class E(x: C.«P») }",
        ],
    );
}

/// A class of the same name elsewhere gives no access.
#[test]
fn a_namesake_of_the_declaring_class_is_not_inside_it() {
    hidden(
        &fixture(),
        "private",
        &[
            "class C { private class P }\nclass D { class C { val x: C.D? = null; class D } }",
            "class C { private class P }
             class D { class E { val x: C.«P»? = null } }",
            "class C { class D { private class P }\n val x: D.«P»? = null }",
            "fun f() { class C { val x: D.«P»? = null } }\nclass D { private class P }",
        ],
    );
    hidden(
        &fixture().with("Other.kt", "package other\nclass C { private class P }"),
        "private",
        &["class C { val x: other.C.«P»? = null }"],
    );
}

/// A hidden class hides what it declares, whatever that one's visibility, and
/// the outermost hidden class is the one that is reported.
#[test]
fn a_hidden_qualifier_is_reported_at_its_own_segment() {
    hidden(
        &fixture(),
        "private",
        &[
            "class C { private class P { class Q } }\nfun f(x: C.«P».Q) {}",
            "class C { private class P { private class Q } }\nfun f(x: C.«P».Q) {}",
            "class C { private class P { class Q { class R } } }\nfun f(x: C.«P».Q.R) {}",
            "class C { class P { private class Q } }\nfun f(x: C.P.«Q») {}",
            "class C { private class P { class Q } }\nfun C.«P».Q.f() {}",
            "class C { private class P { class Q }\n fun f(x: C.P.Q) {} }",
        ],
    );
}

/// A private top-level class is visible in its file, whatever the class.
#[test]
fn a_private_top_level_class_is_hidden_from_another_file() {
    const TOP: &str = "package top\nprivate class Own\nclass Shown\n";
    let fixture = fixture().with("Top.kt", TOP);
    hidden(
        &fixture,
        "private",
        &[
            "fun f(x: top.«Own») {}",
            "fun f(x: top.Shown) {}",
            "private class Own\nfun f(x: Own) {}",
            "private class Own\nclass C { val x: Own? = null }",
        ],
    );
}

/// A protected nested class is for its class and the bodies of the subclasses.
/// The supertypes a class writes stand outside it.
#[test]
fn a_protected_nested_class_is_hidden_outside_the_subclasses() {
    hidden(
        &fixture(),
        "protected",
        &[
            "open class C { protected class N }\nprivate fun f(x: C.«N») {}",
            "open class C { protected class N\n private fun f(x: N) {} }",
            "open class C { protected class N\n class D { private val x: N? = null } }",
            "open class C { protected class N }\nprivate class D { private val x: C.«N»? = null }",
            "open class C { protected class N }\nclass D : C() { private val x: N? = null }",
            "open class C { protected class N }\nclass D : C() { private val x: C.N? = null }",
            "open class C { protected class N }
             class D : C() { class E { private val x: N? = null } }",
            "open class C { protected class N }
             class D : C() { companion object { private val x: N? = null } }",
            "open class C { protected class N }
             open class D : C()\nclass E : D() { private val x: C.N? = null }",
            "open class C { protected class N }
             private val o = object : C() { private val x: N? = null }",
            "open class C { protected class N }
             fun f() { class D : C() { val x: N? = null }\n class E { val x: C.«N»? = null } }",
            "open class C { protected interface N }\nclass D : C.«N»",
            "class Box<T>\ninterface Face<T>\nopen class C { protected class N }
             class D : C(), Face<C.«N»> { private val x: N? = null }",
            "open class C { companion object { protected class N }\n private fun f(x: N) {} }",
            "open class C { companion object { protected class N } }
             class D : C() { private fun f(x: C.Companion.«N») {} }",
            "open class C { protected class N { class M } }\nprivate fun f(x: C.«N».M) {}",
        ],
    );
}

/// A supertype that doesn't resolve could be the class that gives access.
#[test]
fn an_unknown_supertype_leaves_a_protected_class_undecided() {
    hidden(
        &fixture(),
        "protected",
        &[
            "open class C { protected class N }\nclass D : Gone() { private val x: C.N? = null }",
            "open class C { protected class N }\nopen class B
             class D : B() { private val x: C.«N»? = null }",
        ],
    );
}

const LIBRARY: &str = "package lib
internal class Own { class In }\nclass Shown { internal class Part }
internal typealias Name = Shown\ntypealias Open = Shown
class Holder { internal typealias Member = Shown }\n";

/// An internal class or typealias is for its own module.
#[test]
fn an_internal_declaration_is_hidden_from_another_module() {
    let sources = [
        "fun f(x: lib.«Own») {}",
        "fun f(x: lib.«Own».In) {}",
        "fun f(x: lib.Shown) {}",
        "fun f(x: lib.Shown.«Part») {}",
        "fun f(x: lib.«Name») {}",
        "fun f(x: lib.Open) {}",
        "import lib.*\nfun f(x: Shown) {}",
    ];
    hidden(
        &fixture().with_apart("lib/Library.kt", LIBRARY),
        "internal",
        &sources,
    );
    // The same files in one module show everything.
    for source in sources {
        fixture()
            .with("lib/Library.kt", LIBRARY)
            .silent(&source.replace(['«', '»'], ""));
    }
}

/// A member alias is hidden by its own visibility as a top-level one is.
#[test]
fn an_internal_member_alias_is_hidden_from_another_module() {
    let fixture = fixture().with_apart("lib/Library.kt", LIBRARY);
    hidden(&fixture, "internal", &["fun f(x: lib.Holder.«Member») {}"]);
}

/// A member alias is for the classes that a nested class of its visibility is.
#[test]
fn a_member_alias_is_hidden_outside_its_class() {
    const ALIASES: &str = "class X
open class C { private typealias Own = X\n protected typealias Kin = X
 typealias Open = X\n fun f(x: Own, y: Kin, z: C.Own) {} }\n";
    let hidden_from = |visibility, source: &str| {
        hidden(&fixture(), visibility, &[&format!("{ALIASES}{source}")]);
    };
    hidden_from("private", "fun g(x: C.«Own») {}");
    hidden_from("private", "class D : C() { fun g(x: C.«Own») {} }");
    hidden_from("protected", "fun g(x: C.«Kin») {}");
    hidden_from("protected", "class D { fun g(x: List<C.«Kin»>) {} }");
    hidden_from("protected", "class D : C() { fun g(x: Kin, y: C.Kin) {} }");
    hidden_from("protected", "fun g(x: C.Open, y: C.Gone) {}");
}

/// Java's default access ends with the package, and its `protected` isn't
/// modeled, so it is never reported.
#[test]
fn a_java_class_is_hidden_by_its_own_rules() {
    const JAVA: &str = "package jp;
public class Shown { protected static class Kin {} private static class Own {} }
class Pack {}\n";
    let fixture = fixture().with("jp/Shown.java", JAVA);
    hidden(
        &fixture,
        "package-private",
        &[
            "fun f(x: jp.«Pack») {}",
            "fun f(x: jp.Shown) {}",
            "package jp\nfun f(x: Pack) {}",
            "fun f(x: jp.Shown.Kin) {}",
        ],
    );
    hidden(&fixture, "private", &["fun f(x: jp.Shown.«Own») {}"]);
}

#[test]
fn a_type_that_names_no_class_is_not_hidden() {
    hidden(
        &fixture(),
        "private",
        &[
            "fun f(x: Gone) {}",
            "fun f(x: gone.Gone) {}",
            "fun <T> f(x: T) {}",
            "class C { private class P }\nfun f(x: C.Gone) {}",
            // A local class is visible in its body.
            "fun f() { class L { inner class M }\n val x: L.M? = null }",
        ],
    );
    let fixture = fixture().malformed();
    for source in [
        "fun f(x: ) {}",
        "class C { private class P }\nfun f(x: C.) {}",
    ] {
        fixture.silent(source);
    }
}

/// Each visibility of a nested class against each place that can write it. The
/// flags tell whether the place is inside the class and whether it is inside a
/// subclass of it.
#[test]
fn a_nested_class_is_hidden_by_its_visibility_and_the_place() {
    let places = [
        ("open class C { V class N\n fun f(x: C.N) {} }", true, false),
        (
            "open class C { V class N\n class D { fun f(x: C.N) {} } }",
            true,
            false,
        ),
        (
            "open class C { V class N\n companion object { fun f(x: C.N) {} } }",
            true,
            false,
        ),
        (
            "open class C { V class N\n val x = object { fun f(x: C.N) {} } }",
            true,
            false,
        ),
        (
            "open class C { V class N }\nclass D : C() { fun f(x: C.N) {} }",
            false,
            true,
        ),
        (
            "open class C { V class N }\nclass D : C() { class E { fun f(x: C.N) {} } }",
            false,
            true,
        ),
        (
            "open class C { V class N }\nval x = object : C() { fun f(x: C.N) {} }",
            false,
            true,
        ),
        (
            "open class C { V class N }\nclass D { fun f(x: C.N) {} }",
            false,
            false,
        ),
        (
            "open class C { V class N }\nclass D(val c: C) { val x: C.N? = null }",
            false,
            false,
        ),
        ("open class C { V class N }\nfun f(x: C.N) {}", false, false),
        (
            "open class C { V class N }\nfun C.f(x: C.N) {}",
            false,
            false,
        ),
        (
            "open class C { V class N }\nfun f() { class D { val x: C.N? = null } }",
            false,
            false,
        ),
    ];
    for (place, inside, in_subclass) in places {
        for (visibility, shown) in [
            ("private", inside),
            ("protected", inside || in_subclass),
            ("internal", true),
            ("public", true),
        ] {
            let source = place.replace('V', visibility);
            let source = match shown {
                true => source,
                false => source.replace("C.N", "C.«N»"),
            };
            hidden(&fixture(), visibility, &[&source]);
        }
    }
}

/// The name is reported alone, whatever wraps it.
#[test]
fn a_hidden_class_is_found_in_every_type_form() {
    let source = |written: &str| {
        format!("class Box<T>\nannotation class Tag\nopen class C {{ private class N }}\n{written}")
    };
    for written in [
        "fun f(x: C.«N»?) {}",
        "fun f(x: (C.«N»)) {}",
        "fun f(x: @Tag C.«N») {}",
        "fun f(x: Box<in C.«N»>) {}",
        "fun f(x: (C.«N») -> C.«N») {}",
        "fun f(x: C.«N».() -> Box<C.«N»>) {}",
        "fun f(): C.«N»? = null",
        "fun C.«N».f() {}",
        "val C.«N».x: C.«N»? get() = null",
        "fun <T : C.«N»> f() {}",
        "fun <T> f() where T : C.«N» {}",
        "fun f(x: Any) = x as C.«N»",
        "fun f(x: Any) = x as? C.«N»",
        "fun f(x: Any) = when (x) { is C.«N» -> 1; else -> 2 }",
        "fun f(x: `C`.«`N`») {}",
        "class D { constructor(x: C.«N») }",
    ] {
        let marked = source(written);
        let count = marked.matches('«').count();
        let expected = vec![(DiagnosticKind::KInaccessibleType, &["N", "private"][..]); count];
        fixture().reports(&marked, &expected);
    }
}

/// The report follows an edit of the file that declares the class.
#[test]
fn a_report_follows_the_visibility_of_a_class_in_another_file() {
    let mut db = TestDb::new();
    let (types, _) = db.add_file_at("Types.kt", "class C { private class N }", Language::Kotlin);
    let (file, _) = db.add_file_at("Main.kt", "fun f(x: C.N) {}", Language::Kotlin);
    db.seal_workspace();
    let found = |db: &TestDb| reports_of(db, file, Box::new(KotlinInaccessibleTypeCheck));
    let report = |visibility: &str| {
        let args = vec!["N".to_string(), visibility.to_string()];
        (11, 12, DiagnosticKind::KInaccessibleType, args)
    };
    for (text, expected) in [
        ("class C { private class N }", vec![report("private")]),
        ("class C { class N }", vec![]),
        (
            "open class C { protected class N }",
            vec![report("protected")],
        ),
        ("class C { internal class N }", vec![]),
        ("class C", vec![]),
    ] {
        db.set_file_text(types, text);
        assert_eq!(found(&db), expected, "after the edit to `{text}`");
    }
}
