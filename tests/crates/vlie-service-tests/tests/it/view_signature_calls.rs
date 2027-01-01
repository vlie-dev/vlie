// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The overload and the parameter that signature help marks for a call.

use vlie_core::Language::{self, Java, Kotlin};
use vlie_salsa::AvailabilityLevel::{self, FullSemantic, FullyParsed};
use vlie_salsa::TestDb;

use vlie_ide_signature::{SignatureHelp, signature_help};

const BOTH: &[AvailabilityLevel] = &[FullyParsed, FullSemantic];
const SEMANTIC: &[AvailabilityLevel] = &[FullSemantic];

/// The help at the `|` of `text`, beside the files `others`.
fn help(
    level: AvailabilityLevel,
    others: &[(&str, Language)],
    language: Language,
    text: &str,
) -> Option<SignatureHelp> {
    let at = u32::try_from(text.find('|').unwrap()).unwrap();
    let mut db = TestDb::at_availability(level);
    for (other, language) in others {
        db.add_file_lang(other, *language);
    }
    let file = db.add_file_lang(&text.replacen('|', "", 1), language).0;
    db.seal_workspace();
    signature_help(db.db(), file, at.into())
}

/// A call with a `|` in it, and the overload and the parameter marked there.
type Case<'a> = (&'a str, &'a str, Option<usize>);

/// Checks each call of `cases` in a Kotlin function under `declared`.
#[track_caller]
fn check(levels: &[AvailabilityLevel], declared: &str, cases: &[Case<'_>]) {
    for (call, label, parameter) in cases {
        let text = format!("{declared}\nfun caller() {{ {call} }}\n");
        check_text(levels, &[], Kotlin, (&text, label, *parameter));
    }
}

#[track_caller]
fn check_text(
    levels: &[AvailabilityLevel],
    others: &[(&str, Language)],
    language: Language,
    (text, label, parameter): Case<'_>,
) {
    for &level in levels {
        let found = help(level, others, language, text);
        let active = found.as_ref().map(|found| {
            let signature = &found.signatures[found.active_signature];
            (signature.label.as_str(), signature.active_parameter)
        });
        assert_eq!(
            active,
            Some((label, parameter)),
            "{level:?} {text}: {found:#?}"
        );
    }
}

/// REQ-1369: the empty parentheses before a lambda pass nothing, so the
/// overload with the lambda's parameter alone takes the call, and an overload
/// whose last parameter takes no function doesn't.
#[test]
fn empty_parentheses_before_a_lambda_pass_no_argument() {
    let label = "r(block: () -> Unit)";
    check(
        BOTH,
        "fun r(block: () -> Unit) {}\nfun r(a: Int, block: () -> Unit) {}",
        &[
            ("r(|) {}", label, None),
            ("r(|1) {}", "r(a: Int, block: () -> Unit)", Some(0)),
            ("r(1, |) {}", "r(a: Int, block: () -> Unit)", None),
        ],
    );
    check(
        BOTH,
        "fun r(a: Int) {}\nfun r(a: Int, block: () -> Unit) {}\nfun r(block: () -> Unit) {}",
        &[("r(|) {}", label, None)],
    );
    check(
        SEMANTIC,
        "fun interface Act { fun go() }\nfun r(a: Int) {}\nfun r(a: Int, act: Act) {}",
        &[("r(|) {}", "r(a: Int, act: Act)", Some(0))],
    );
}

/// REQ-8777: the lambda after the parentheses has the last parameter, which
/// no argument without a name in them is passed to.
#[test]
fn a_lambda_keeps_the_last_parameter() {
    let label = "m(a: Int, b: Int, block: () -> Unit)";
    check(
        BOTH,
        "fun m(a: Int = 0, b: Int = 0, block: () -> Unit) {}\n\
         fun l(vararg xs: Int, block: () -> Unit) {}",
        &[
            ("m(|) {}", label, Some(0)),
            ("m(1, |) {}", label, Some(1)),
            ("m(b = |1) {}", label, Some(1)),
            ("m(1, 2, |) {}", label, None),
            ("l(|) {}", "l(vararg xs: Int, block: () -> Unit)", Some(0)),
            (
                "l(1, |2) {}",
                "l(vararg xs: Int, block: () -> Unit)",
                Some(0),
            ),
        ],
    );
}

/// REQ-1369: a comma after the last argument passes none in Kotlin until the
/// cursor is behind it, and one more in Java.
#[test]
fn a_comma_after_the_last_argument_passes_none_before_the_cursor() {
    let declared = "fun s(a: Int) {}\nfun s(a: Int, b: Int) {}";
    let (one, two) = ("s(a: Int)", "s(a: Int, b: Int)");
    check(
        BOTH,
        declared,
        &[
            ("s(|1, )", one, Some(0)),
            ("s(1, |)", two, Some(1)),
            ("s(1, 2|, )", two, Some(1)),
        ],
    );
    check(BOTH, declared, &[("s(1, 2, |)", two, None)]);
    let java = "class A { void s(int a) {} void s(int a, int b) {} void f() { s(|1, ); } }";
    check_text(
        &[FullyParsed],
        &[],
        Java,
        (java, "s(int a, int b)", Some(0)),
    );
}

/// REQ-8777: an argument whose name no overload has is at no parameter, and
/// an overload without the name isn't the active one.
#[test]
fn an_unmatched_name_has_no_parameter() {
    let declared = "fun n(a: Int) {}\nfun n(b: String, c: Int = 0) {}\nfun v(vararg xs: Int) {}";
    check(
        BOTH,
        declared,
        &[
            ("n(b = |\"\")", "n(b: String, c: Int)", Some(0)),
            ("n(zz = |1)", "n(a: Int)", None),
            ("n(zz = 1, c = |1)", "n(b: String, c: Int)", Some(1)),
            ("v(zz = |1)", "v(vararg xs: Int)", None),
        ],
    );
}

/// REQ-8777: names and positions mix as Kotlin allows: an argument without a
/// name follows named ones only where each is in its own position.
#[test]
fn named_and_positional_arguments_share_the_parameters() {
    let label = "w(a: Int, b: Int, c: Int)";
    check(
        BOTH,
        "fun w(a: Int, b: Int, c: Int = 0) {}",
        &[
            ("w(b = 1, a = |2)", label, Some(0)),
            ("w(b = 1, |2)", label, None),
            ("w(b = 1, |)", label, None),
            ("w(a = 1, |2)", label, Some(1)),
            ("w(a = 1, b = 2, |3)", label, Some(2)),
            ("w(1, a = |2)", label, None),
            ("w(1, 2, 3, |4)", label, None),
        ],
    );
    let label = "v(a: Int, vararg xs: Int, z: String)";
    check(
        BOTH,
        "fun v(a: Int, vararg xs: Int, z: String = \"\") {}",
        &[
            ("v(1, 2, |3)", label, Some(1)),
            ("v(1, *intArrayOf(2), |3)", label, Some(1)),
            ("v(1, 2, z = |\"\")", label, Some(2)),
            ("v(1, xs = |intArrayOf())", label, Some(1)),
        ],
    );
}

/// REQ-1369: of the overloads that take the arguments, the one whose other
/// parameters have defaults comes before one that needs more.
#[test]
fn an_overload_with_defaults_takes_a_short_call() {
    let label = "d(a: Int, b: Int, c: Int)";
    check(
        BOTH,
        "fun d(a: Int, b: String) {}\nfun d(a: Int, b: Int = 0, c: Int = 0) {}",
        &[("d(|1)", label, Some(0)), ("d(1, c = |2)", label, Some(2))],
    );
    check_text(
        SEMANTIC,
        &[],
        Kotlin,
        (
            "fun f() { fun q(a: Int = 0, b: Int = 0) {}\n q(b = |1) }",
            "q(a: Int, b: Int)",
            Some(1),
        ),
    );
}

/// REQ-8777: Kotlin names no parameter of a Java method, and passes a Java
/// variable-arity parameter any number of arguments, as Java does.
#[test]
fn a_java_method_takes_arguments_by_position() {
    let java = "public class J { public static void s(int a, String... rest) {} }";
    let label = match help(FullSemantic, &[(java, Java)], Kotlin, "fun f() { J.s(|1) }") {
        Some(found) => found.signatures[0].label.clone(),
        None => String::new(),
    };
    for (call, parameter) in [
        ("J.s(1, \"a\", |\"b\")", Some(1)),
        ("J.s(1, |)", Some(1)),
        ("J.s(a = |1)", None),
    ] {
        let text = format!("fun f() {{ {call} }}");
        check_text(
            SEMANTIC,
            &[(java, Java)],
            Kotlin,
            (&text, &label, parameter),
        );
    }
    let own = "class A { void v(String s, int... xs) {} void f() { v(\"\", 1, |2); } }";
    check_text(BOTH, &[], Java, (own, "v(String s, int... xs)", Some(1)));
}

/// REQ-8777: the constructor calls without a constructor's name pass their
/// arguments by the same rules.
#[test]
fn constructor_calls_pass_named_arguments() {
    for (text, label, parameter) in [
        (
            "enum class E(val a: Int, val b: Int = 0) { X(b = |1, a = 2) }",
            "E(a: Int, b: Int)",
            1,
        ),
        (
            "open class B(a: Int, b: Int = 0)\nclass C : B(b = |1, a = 2)",
            "B(a: Int, b: Int)",
            1,
        ),
        (
            "open class B(a: Int, b: Int = 0)\nval o = object : B(b = 1, a = |2) {}",
            "B(a: Int, b: Int)",
            0,
        ),
        (
            "class C(a: Int, b: Int = 0) { constructor(s: String) : this(b = |1, a = 2) }",
            "C(a: Int, b: Int)",
            1,
        ),
    ] {
        check_text(SEMANTIC, &[], Kotlin, (text, label, Some(parameter)));
    }
}

/// REQ-1369: an annotation's constructor is the one of the class that its
/// whole name denotes where it is written.
#[test]
fn an_annotation_lists_the_constructors_of_the_class_it_names() {
    let library = "package p\nannotation class An(val a: Int, val b: Int) {\n \
                   annotation class In(val x: Int, val y: Int)\n}\nclass Out { \
                   annotation class An(val o: Int, val u: Int) }";
    let near = "annotation class An(val z: String)";
    let far = "An(a: Int, b: Int)";
    let cases = [
        ("@p.An(1, |2) class C", far, 1),
        ("@An(|\"\") class C", "An(z: String)", 0),
        ("@p.An.In(1, |2) class C", "In(x: Int, y: Int)", 1),
        ("@p.Out.An(1, |2) class C", "An(o: Int, u: Int)", 1),
        ("@Other(1, |2) class C", far, 1),
        ("@Alias(1, |2) class C", far, 1),
        ("class C(@field:p.An(1, |2) val x: Int)", far, 1),
        ("class C { @get:Other(1, |2) val x = 1 }", far, 1),
        ("@[p.An(1, |2) Suppress(\"\")] class C", far, 1),
        ("@[Suppress(\"\") p.An(1, |2)] class C", far, 1),
        ("val x: @p.An(1, |2) Int = 1", far, 1),
        ("fun f() { @p.An(1, |2) val x = 1 }", far, 1),
        (
            "@An(|\"\") class C { annotation class An(val own: Int) }",
            "An(z: String)",
            0,
        ),
        (
            "class C { @An(|1) fun f() {}\n annotation class An(val own: Int) }",
            "An(own: Int)",
            0,
        ),
        (
            "annotation class Many(val v: p.An)\n@Many(p.An(1, |2)) class C",
            far,
            1,
        ),
        (
            "annotation class Many(val v: p.An)\n@Many(p.An(1, |)) class C",
            far,
            1,
        ),
        (
            "annotation class Many(val v: p.An)\n@Many(Other(1, |)) class C",
            far,
            1,
        ),
        ("fun f() { p.An(1, |) }", far, 1),
        ("fun f() { p.An.In(1, |) }", "In(x: Int, y: Int)", 1),
        ("fun f() { Other.In(1, |) }", "In(x: Int, y: Int)", 1),
    ];
    for (site, label, parameter) in cases {
        let text =
            format!("package q\nimport p.An as Other\ntypealias Alias = p.An\n{near}\n{site}\n");
        check_text(
            SEMANTIC,
            &[(library, Kotlin)],
            Kotlin,
            (&text, label, Some(parameter)),
        );
    }
    let file = format!("@file:p.An(1, |2)\npackage q\n{near}");
    check_text(
        SEMANTIC,
        &[(library, Kotlin)],
        Kotlin,
        (&file, far, Some(1)),
    );
    let unknown = format!("package q\n{near}\n@none.An(1, |2) class C");
    assert_eq!(
        help(FullSemantic, &[(library, Kotlin)], Kotlin, &unknown),
        None
    );
}

/// The labels of the help at the `|` of `call` in a Kotlin function under
/// `declared`.
fn labels(java: &str, declared: &str, call: &str) -> Vec<String> {
    let text = format!("{declared}\n{call}\n");
    help(FullSemantic, &[(java, Java)], Kotlin, &text)
        .into_iter()
        .flat_map(|found| found.signatures)
        .map(|signature| signature.label)
        .collect()
}

/// REQ-1369: a call that writes no `invoke` calls an operator, one that
/// writes it any function of the name.
#[test]
fn a_call_of_a_value_lists_operators_alone() {
    let declared = "class C { fun invoke(a: Int) {}\n operator fun invoke(s: String) {} }
fun C.invoke(a: Int, b: Int) {}
operator fun C.invoke(s: String, t: String) {}
class Plain { fun invoke(a: Int) {} }
class ByExtension { fun invoke(a: Int) {} }
operator fun ByExtension.invoke(s: String) {}
open class Base { open operator fun invoke(a: Int) {} }
class Child : Base() { override fun invoke(a: Int) {} }
object Alone { fun invoke(n: Int) {} }
class Holder(val c: C)";
    let java = "public class J { public void invoke(int a) {} }";
    let operators = &["invoke(s: String)", "invoke(s: String, t: String)"][..];
    for (call, expected) in [
        ("fun f(c: C) { c(|\"\") }", operators),
        ("fun f(c: C) { c(|1) }", operators),
        ("fun f(h: Holder) { h.c(|\"\") }", operators),
        (
            "fun f(c: C) { c.invoke(|1) }",
            &[
                "invoke(a: Int)",
                "invoke(s: String)",
                "invoke(a: Int, b: Int)",
                "invoke(s: String, t: String)",
            ],
        ),
        ("fun f(p: Plain) { p(|1) }", &[]),
        ("fun f(p: Plain) { p.invoke(|1) }", &["invoke(a: Int)"]),
        ("fun f(e: ByExtension) { e(|1) }", &["invoke(s: String)"]),
        ("fun f(c: Child) { c(|1) }", &["invoke(a: Int)"]),
        ("fun f() { Alone(|1) }", &[]),
        ("fun f() { Alone.invoke(|1) }", &["invoke(n: Int)"]),
    ] {
        assert_eq!(labels(java, declared, call), expected, "{call}");
    }
    let found = labels(java, declared, "fun f(j: J) { j(|1) }");
    assert!(
        matches!(&found[..], [label] if label.contains("invoke(")),
        "{found:?}"
    );
}

/// The help for `call` in a Kotlin file beside `others`: each label, and the
/// label and the parameter that are marked.
fn marked(others: &[(&str, Language)], text: &str) -> Option<(Vec<String>, usize, Option<usize>)> {
    let found = help(FullSemantic, others, Kotlin, text)?;
    let active = found.signatures[found.active_signature].active_parameter;
    let labels = found
        .signatures
        .into_iter()
        .map(|signature| signature.label)
        .collect();
    Some((labels, found.active_signature, active))
}

/// REQ-8777: a Java method that overrides a Kotlin function has the names
/// that the function gives its parameters, and no others.
#[test]
fn a_java_override_has_the_names_of_the_kotlin_function() {
    let others = [
        (
            "open class Base { open fun f(a: Int, b: Int = 1) {}\n open fun g(a: Int) {} }\n\
             interface One { fun h(p: Int) }\ninterface Two { fun h(q: Int) }",
            Kotlin,
        ),
        (
            "public class Sub extends Base { public void f(int x, int y) {} \
             public void g(String s) {} }",
            Java,
        ),
        (
            "public class Deep extends Sub { public void f(int v, int w) {} }",
            Java,
        ),
        (
            "public class Both implements One, Two { public void h(int x) {} }",
            Java,
        ),
    ];
    for (call, parameter) in [
        ("Sub().f(b = |1, a = 2)", Some(1)),
        ("Sub().f(b = 1, a = |2)", Some(0)),
        ("Sub().f(1, |2)", Some(1)),
        ("Sub().f(x = |1)", None),
        ("Deep().f(b = |1)", Some(1)),
        ("Deep().f(w = |1)", None),
        ("Both().h(p = |1)", None),
        ("Both().h(|1)", Some(0)),
    ] {
        let found = marked(&others, &format!("fun f() {{ {call} }}"));
        assert_eq!(
            found.as_ref().map(|found| found.2),
            Some(parameter),
            "{call}: {found:?}"
        );
    }
    let found = marked(&others, "fun f() { Sub().f(|1) }").unwrap();
    assert!(found.0[0].contains("f(a: Int, b: Int"), "{found:?}");
    // The overload the class adds takes no name.
    let found = marked(&others, "fun f() { Sub().g(s = |\"\") }").unwrap();
    assert_eq!(found.2, None, "{found:?}");
}

/// REQ-1369: an override inherits the defaults of the function it overrides,
/// so a call that leaves them out fits it.
#[test]
fn an_override_inherits_the_defaults_for_the_ranking() {
    let base = (
        "open class Base { open fun f(a: Int, b: Int = 1) {} }",
        Kotlin,
    );
    let kotlin = (
        "class Kid : Base() { fun f(a: Int, s: String) {}\n override fun f(a: Int, b: Int) {} }",
        Kotlin,
    );
    let java = (
        "public class Kid extends Base { public void f(int a, String s) {} \
         public void f(int x, int y) {} }",
        Java,
    );
    let plain = (
        "class Kid : Base() { fun f(a: Int, s: String) {}\n fun f(a: Int, b: Long) {} }",
        Kotlin,
    );
    for kid in [kotlin, java, plain] {
        // The call has an error, so inference chooses none.
        let found = help(
            FullSemantic,
            &[base, kid],
            Kotlin,
            "fun f() { Kid().f(lost|) }",
        )
        .unwrap();
        let label = &found.signatures[found.active_signature].label;
        assert!(label.contains("f(a: Int, b: Int"), "{kid:?}: {found:#?}");
    }
}

/// REQ-1369, REQ-8777: a Kotlin annotation whose class Java declares shows its
/// elements, `value` first. An argument without a name goes to `value`, which
/// takes any number of them where it is an array.
#[test]
fn a_java_annotation_shows_its_elements() {
    let others = [
        (
            "package p; public @interface Ann { int count() default 0; String[] value(); \
             Class<?>[] types() default {}; }",
            Java,
        ),
        (
            "package p; public @interface Solo { int count() default 1; String value(); }",
            Java,
        ),
        ("package p; public @interface None { int count(); }", Java),
        ("package p; public @interface Empty { }", Java),
        (
            "package p\nannotation class Many(val anns: Array<Ann>)",
            Kotlin,
        ),
    ];
    let ann = "Ann(vararg value: String, count: Int, types: Array<KClass<*>>)";
    let solo = "Solo(value: String, count: Int)";
    for (site, label, parameter) in [
        ("@Ann(|)", ann, Some(0)),
        ("@Ann(\"\", |\"\")", ann, Some(0)),
        ("@Ann(\"\", count = |1)", ann, Some(1)),
        ("@Ann(count = 1, value = |[\"\"])", ann, Some(0)),
        ("@Ann(count = 1, |)", ann, None),
        ("@Ann(lost = |1)", ann, None),
        ("@p.Ann(types = |[])", ann, Some(2)),
        ("@Solo(|\"\")", solo, Some(0)),
        ("@Solo(\"\", |1)", solo, None),
        ("@Solo(\"\", count = |1)", solo, Some(1)),
        ("@None(|1)", "None(count: Int)", None),
        ("@None(count = |1)", "None(count: Int)", Some(0)),
        ("@Empty(|)", "Empty()", None),
        ("@Many([Ann(\"\", count = |1)])", ann, Some(1)),
        ("@Many([p.Ann(|)])", ann, Some(0)),
    ] {
        let text = format!("import p.*\n{site} class C");
        assert_eq!(
            marked(&others, &text),
            Some((vec![label.to_owned()], 0, parameter)),
            "{site}"
        );
    }
    let call = "import p.*\nfun f() { Ann(\"\", count = |1) }";
    assert_eq!(
        marked(&others, call),
        Some((vec![ann.to_owned()], 0, Some(1)))
    );
    // An annotation is no constructor to Java.
    let java = "@p.Ann(|) class D {}";
    assert_eq!(help(FullSemantic, &others, Java, java), None);
}

/// REQ-1369, REQ-8777: the JDK's classes have the names of the Kotlin types
/// they implement, and its annotations their elements.
#[test]
fn a_jdk_class_has_the_names_of_the_kotlin_type() {
    let image = vlie_binary_archives::detect_jdk()
        .path()
        .map(std::path::Path::to_path_buf);
    let library = vlie_binary_archives::detect_kotlin_stdlib();
    if vlie_fixtures::testing::lacks("a JDK", image.is_some())
        || vlie_fixtures::testing::lacks("the Kotlin standard library", library.is_some())
    {
        return;
    }
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = [image, library]
        .into_iter()
        .flatten()
        .zip([0x61u8, 0x62])
        .map(|(path, hash)| vlie_salsa::JarEntry::new(path, [hash; 16]))
        .collect();
    let mut db = TestDb::new();
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    let file = db.add_kotlin("").0;
    db.seal_workspace();
    let list = "java.util.ArrayList<Int>()";
    let map = "java.util.HashMap<String, Int>()";
    for (text, label, parameter) in [
        (
            format!("fun f() {{ {list}.add(index = |0, element = 1) }}"),
            "add(index: Int, ",
            Some(0),
        ),
        (
            format!("fun f() {{ {list}.add(element = |1) }}"),
            "add(element: Int",
            Some(0),
        ),
        (
            format!("fun f() {{ {map}.put(value = |1, key = \"\") }}"),
            "put(key: String",
            Some(1),
        ),
        (
            format!("fun f() {{ {list}.ensureCapacity(minCapacity = |1) }}"),
            "ensureCapacity(",
            None,
        ),
        (
            "@java.lang.SuppressWarnings(\"\", |\"\") class C".to_owned(),
            "SuppressWarnings(vararg value: String)",
            Some(0),
        ),
    ] {
        let at = u32::try_from(text.find('|').unwrap()).unwrap();
        db.set_file_text(file, &text.replacen('|', "", 1));
        let found = signature_help(db.db(), file, at.into()).expect(&text);
        let active = &found.signatures[found.active_signature];
        assert!(active.label.contains(label), "{text}: {active:?}");
        assert_eq!(active.active_parameter, parameter, "{text}: {active:?}");
    }
}
