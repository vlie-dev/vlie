// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `AddImport` where an import takes the simple name, so the use is written
//! in full: each spelling is re-analyzed, and none is offered where the
//! language has none.

use vlie_salsa::TestDb;

use super::*;

/// The fixture of `user`, a file that imports a missing `Helper` and, in
/// Kotlin, a missing `helper` and `prop`, all of which package `p` declares.
fn conflict(user: &str, language: Language) -> Fixture {
    let (name, source) = if language == Language::Java {
        let source = format!(
            "// ===== file: q/User.java =====
package q;
import missing.Helper;
{user}
// ===== file: p/Helper.java =====
package p;
public class Helper {{ public static void run() {{}} }}
"
        );
        ("User.java", source)
    } else {
        let source = format!(
            "// ===== file: q/User.kt =====
package q
import missing.Helper
import missing.helper
import missing.prop
{user}
// ===== file: p/Helper.kt =====
package p
class Helper {{ companion object {{ fun run() {{}} }} }}
fun helper(): Int = 1
val prop: Int = 1
"
        );
        ("User.kt", source)
    };
    Fixture {
        provider: std::any::type_name::<AddImport>,
        name,
        source: Box::leak(source.into_boxed_str()),
        trigger: Trigger::Diagnostics,
    }
}

const JAVA: &[&str] = &[
    "class User { Object f(Object o) { return (Helper) o; } }",
    "class User { Object o = new Helper(); Class<?> c = Helper.class; }",
    // A variable takes no name from a type position (JLS 6.5.5).
    "class User { void f(int p) { Helper h = new Helper(); } }",
    // The scope of a local class ends with its block, and a method's type
    // parameter with the method (JLS 6.3).
    "class User { void f() { { class p {} } new Helper(); } }",
    "class User { void f() { class L { Helper h; void g(Helper h) {} } } }",
    "class User { <p> void f() {} Helper h; }",
];

const KOTLIN: &[&str] = &[
    "val x = \"$prop and ${prop}\"",
    "val x = \"\"\"$prop\"\"\"",
    "val x = `helper`()",
    "val x: `Helper`? = null",
    "fun f() { `Helper`.run() }",
    "fun f(p: String): Helper? = null",
    // A type parameter hides no package.
    "fun <p> f(h: Helper) {}",
    "val <p> Array<p>.h: Helper? get() = null",
    "typealias User<p> = (p) -> Helper",
    "class User<p> { val h: Helper? = null }",
    "class User<p> { val x = helper() }",
    "class User<p> { inner class N { val x = prop } }",
];

/// REQ-9802, REQ-9806: a qualified name is spelled as its place takes it.
#[test]
fn a_qualified_name_resolves_wherever_it_stands() {
    let mut failures = Vec::new();
    for (language, users) in [(Language::Java, JAVA), (Language::Kotlin, KOTLIN)] {
        for user in users {
            let failed = verify(&AddImport, &conflict(user, language));
            failures.extend(failed.into_iter().map(|f| format!("{user}: {f}")));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

/// REQ-9802: no qualification where a variable, type or type parameter of the
/// package's name obscures it (JLS 6.4.2), or where the form takes no
/// qualified name.
#[test]
fn a_name_that_cannot_be_qualified_offers_nothing() {
    for (language, user) in [
        (
            Language::Java,
            "class User { int p; void f() { Helper.run(); } }",
        ),
        (
            Language::Java,
            "class User { void f(int p) { Helper.run(); } }",
        ),
        (
            Language::Java,
            "class User { void f(int p) { Runnable r = Helper::run; } }",
        ),
        (Language::Java, "class User { static class p {} Helper h; }"),
        (Language::Java, "class User<p> { Helper h; }"),
        (Language::Java, "class User<@Deprecated p> { Helper h; }"),
        (Language::Java, "class User<p> extends Helper {}"),
        (
            Language::Java,
            "class User<p> { void f() { Helper.run(); } }",
        ),
        (Language::Java, "class User<p> { class N { Helper h; } }"),
        (Language::Java, "class User { <p> void f(Helper h) {} }"),
        (
            Language::Java,
            "class User { <p> void f() { new Helper(); } }",
        ),
        (Language::Java, "class User { <p> User(Helper h) {} }"),
        // javac finds the type parameter first and reports the static use.
        (Language::Java, "class User<p> { static Helper h; }"),
        (
            Language::Java,
            "class User<p> { static class N { Helper h; } }",
        ),
        (
            Language::Java,
            "class User { void f() { class p {} new Helper(); } }",
        ),
        (
            Language::Java,
            "class User { void f() { class L { class p {} Helper h; } } }",
        ),
        (Language::Kotlin, "fun f() { class p; Helper.run() }"),
        (Language::Kotlin, "fun f(p: String) { Helper.run() }"),
        (Language::Kotlin, "fun f(p: String) = helper()"),
        (Language::Kotlin, "val p = 1\nval x = prop"),
        (Language::Kotlin, "val x: () -> Int = ::helper"),
        (Language::Kotlin, "val x = ::prop"),
    ] {
        let fixture = conflict(user, language);
        let (diagnostics, actions) = offers(&AddImport, &fixture, &fixture.writer());
        let names = ["Helper", "helper", "prop"];
        assert!(
            diagnostics.iter().any(|d| {
                AddImport.codes().contains(&d.kind) && d.args.iter().any(|a| names.contains(&&**a))
            }),
            "{user} has no unresolved name: {diagnostics:?}"
        );
        assert_eq!(actions, [], "{user}");
    }
}

/// A Kotlin keyword in a Java package's name takes backticks.
#[test]
fn a_package_named_by_a_kotlin_keyword_is_quoted() {
    for import in ["", "import missing.Helper\n"] {
        let source = format!(
            "// ===== file: q/User.kt =====
package q
{import}val x: Helper? = null
// ===== file: in/Helper.java =====
package in.co;
public class Helper {{}}
"
        );
        let fixture = Fixture {
            provider: std::any::type_name::<AddImport>,
            name: "User.kt",
            source: Box::leak(source.into_boxed_str()),
            trigger: Trigger::Diagnostics,
        };
        let failures: Vec<String> = verify(&AddImport, &fixture)
            .into_iter()
            .map(|failed| failed.to_string())
            .collect();
        assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    }
}

/// A range that a changed or shorter file no longer has is stale.
#[test]
fn a_stale_qualification_is_refused() {
    let (db, file) = TestDb::single_java("class A { Helper h; }");
    for (start, end) in [(16, 10), (10, 15), (10, 400), (400, 500), (10, 10)] {
        let data = CodeActionData::QualifyName {
            fqn: "p.Helper".into(),
            start,
            end,
        };
        assert_eq!(
            compute_code_action(db.db(), file, &data, &FormatOptions::default()),
            Err(TransactionError::StaleContent(file.file_id(db.db()))),
            "{start}..{end}"
        );
    }
}
