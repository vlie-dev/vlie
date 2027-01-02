// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language::{self, Java, Kotlin};
use vlie_salsa::AvailabilityLevel::{self, FullSemantic, FullyParsed};
use vlie_test_mocks::TestDb;

use vlie_ide_signature::signature_help;

/// The labels, the active signature and the active parameter at the `|`
/// of `text`.
fn shown(
    text: &str,
    language: Language,
    level: AvailabilityLevel,
) -> Option<(Vec<String>, usize, Option<usize>)> {
    let at = u32::try_from(text.find('|').unwrap()).unwrap();
    let mut db = TestDb::at_availability(level);
    let file = db.add_file_lang(&text.replacen('|', "", 1), language).0;
    db.seal_workspace();
    let help = signature_help(db.db(), file, at.into())?;
    let active = help.signatures[help.active_signature].active_parameter;
    let labels = help.signatures.into_iter().map(|s| s.label).collect();
    Some((labels, help.active_signature, active))
}

/// Checks the active overload's label and the active parameter at each
/// `|`, before inference and with it.
#[track_caller]
fn check(language: Language, cases: &[(&str, &str, usize)]) {
    for level in [FullyParsed, FullSemantic] {
        for (text, label, parameter) in cases {
            let found = shown(text, language, level);
            let active = found
                .as_ref()
                .map(|(labels, signature, parameter)| (labels[*signature].as_str(), *parameter));
            assert_eq!(
                active,
                Some((*label, Some(*parameter))),
                "{level:?} {text}: {found:?}"
            );
        }
    }
}

/// REQ-1370: a list still without its `)` holds the cursor after a
/// nested call, and after blanks that the tree puts outside the list.
#[test]
fn an_unclosed_list_holds_the_cursor() {
    check(
        Java,
        &[
            (
                "class A { int in(int a) { return a; } void out(int a, int b) { out(in(1)|",
                "out(int a, int b)",
                0,
            ),
            (
                "class A { void g(int a, int b) { g(1, |\n } }",
                "g(int a, int b)",
                1,
            ),
            (
                "class A { void g(int a, int b) { g(1,\n    |\n } }",
                "g(int a, int b)",
                1,
            ),
        ],
    );
    check(
        Kotlin,
        &[
            (
                "fun inner(a: Int) = a\nfun outer(a: Int, b: Int) = 1\nval x = outer(inner(1)|",
                "outer(a: Int, b: Int)",
                0,
            ),
            (
                "fun g(a: Int, b: Int) {\n    g(1, |\n}",
                "g(a: Int, b: Int)",
                1,
            ),
        ],
    );
}

/// REQ-8777: every positional argument from a Kotlin `vararg` on is its
/// own, whichever parameter follows it.
#[test]
fn a_vararg_before_the_last_parameter_takes_the_arguments_after_it() {
    let declared = "fun v(vararg xs: Int, name: String) {}\n";
    let label = "v(vararg xs: Int, name: String)";
    check(
        Kotlin,
        &[
            (
                &format!("{declared}fun f() {{ v(1, 2, |3, name = \"\") }}"),
                label,
                0,
            ),
            (
                &format!("{declared}fun f() {{ v(1, 2, name = |\"\") }}"),
                label,
                1,
            ),
        ],
    );
}

/// REQ-1369: every argument from a last parameter that takes any number on
/// belongs to it, before inference too.
#[test]
fn a_last_variadic_parameter_is_known_before_inference() {
    for (language, text) in [
        (
            Java,
            "class A { void v(String s, int... xs) { v(\"\", 1, 2, |3); } }",
        ),
        (
            Kotlin,
            "fun v(s: String, vararg xs: Int) { v(\"\", 1, 2, |3) }",
        ),
    ] {
        let at = u32::try_from(text.find('|').unwrap()).unwrap();
        let mut db = TestDb::at_availability(FullyParsed);
        let file = db.add_file_lang(&text.replacen('|', "", 1), language).0;
        db.seal_workspace();
        for level in [FullyParsed, FullSemantic] {
            db.set_availability(level);
            let help = signature_help(db.db(), file, at.into()).unwrap();
            assert!(help.signatures[0].variadic, "{level:?} {text}");
            assert_eq!(
                help.signatures[0].active_parameter,
                Some(1),
                "{level:?} {text}"
            );
        }
    }
}

/// REQ-8777: an overload without the parameter an argument names isn't
/// the active one, and a name in backticks is the name inside them.
#[test]
fn a_named_argument_selects_the_overload_that_has_it() {
    let declared = "fun g(a: Int) {}\nfun g(b: String, c: Int) {}\n\
                    fun q(`in`: Int, `my name`: Int) {}\n";
    check(
        Kotlin,
        &[
            (
                &format!("{declared}fun f() {{ g(b = |\"\") }}"),
                "g(b: String, c: Int)",
                0,
            ),
            (
                &format!("{declared}fun f() {{ g(c = 1, b = |\"\") }}"),
                "g(b: String, c: Int)",
                0,
            ),
            (
                &format!("{declared}fun f() {{ q(`my name` = |1, `in` = 2) }}"),
                "q(`in`: Int, `my name`: Int)",
                1,
            ),
        ],
    );
}

/// REQ-1369: a Kotlin lambda after the parentheses, a labeled or an
/// annotated one too, is the argument of the last parameter, and the
/// cursor before it is at another one or at none.
#[test]
fn a_trailing_lambda_takes_the_last_parameter() {
    let declared = "fun r(a: Int) {}\nfun r(a: Int, block: () -> Unit) {}\n\
                    fun only(block: () -> Unit) {}\n";
    let label = "r(a: Int, block: () -> Unit)";
    check(
        Kotlin,
        &[
            (&format!("{declared}fun f() {{ r(|) {{}} }}"), label, 0),
            (
                &format!("{declared}fun f() {{ r(|missing) {{}} }}"),
                label,
                0,
            ),
            (&format!("{declared}fun f() {{ r(|1) x@{{}} }}"), label, 0),
            (
                &format!("{declared}fun f() {{ r(|1) @Suppress(\"x\") {{}} }}"),
                label,
                0,
            ),
        ],
    );
    for level in [FullyParsed, FullSemantic] {
        let found = shown(
            &format!("{declared}fun f() {{ only(|) {{}} }}"),
            Kotlin,
            level,
        );
        assert_eq!(
            found,
            Some((vec!["only(block: () -> Unit)".to_owned()], 0, None))
        );
    }
}

/// REQ-1369: an enum constant's arguments and those an object expression
/// passes to its superclass are a constructor's, and an unfinished
/// `this(` or `super(` lists the constructors it can mean.
#[test]
fn a_call_of_a_constructor_without_its_name_lists_the_constructors() {
    for (language, text, label) in [
        (
            Java,
            "enum E { X(1, |2); E(int a, int b) {} }",
            "E(int a, int b)",
        ),
        (
            Kotlin,
            "enum class E(a: Int, b: Int) { X(1, |2) }",
            "E(a: Int, b: Int)",
        ),
        (
            Kotlin,
            "open class B(a: Int, b: Int)\nfun f() = object : B(1, |2) {}",
            "B(a: Int, b: Int)",
        ),
        (
            Java,
            "class A { A() { this(1, |); } A(int a, int b) {} }",
            "A(int a, int b)",
        ),
        (
            Java,
            "class S {} class B<T> { B(T a, int b) {} }\n\
             class A extends B<S> { A() { super(null, |); } }",
            "B(S a, int b)",
        ),
        (
            Kotlin,
            "annotation class An(val a: Int, val b: Int)\n@An(1, |2) class C",
            "An(a: Int, b: Int)",
        ),
    ] {
        let found = shown(text, language, FullSemantic);
        let active = found
            .as_ref()
            .map(|(labels, at, parameter)| (labels[*at].as_str(), *parameter));
        assert_eq!(active, Some((label, Some(1))), "{text}: {found:?}");
    }
}
