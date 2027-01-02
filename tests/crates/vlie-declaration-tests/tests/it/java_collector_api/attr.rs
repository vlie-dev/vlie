// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Modifiers and annotations of Java declarations.

use vlie_item_tree::{Annotation, AnnotationArgument, Modifiers, Visibility};

use super::{access, annotated_by, check_headers, class, words};

#[test]
fn each_modifier_keyword_sets_its_own_modifier() {
    for (written, visibility, expected) in [
        ("", Visibility::PackagePrivate, &[][..]),
        ("public", Visibility::Public, &[]),
        ("protected", Visibility::Protected, &[]),
        ("private", Visibility::Private, &[]),
        ("abstract", Visibility::PackagePrivate, &["abstract"]),
        ("final", Visibility::PackagePrivate, &["final"]),
        ("static", Visibility::PackagePrivate, &["static"]),
        ("native", Visibility::PackagePrivate, &["native"]),
        (
            "synchronized",
            Visibility::PackagePrivate,
            &["synchronized"],
        ),
        ("transient", Visibility::PackagePrivate, &["transient"]),
        ("volatile", Visibility::PackagePrivate, &["volatile"]),
        ("strictfp", Visibility::PackagePrivate, &["strictfp"]),
        ("default", Visibility::PackagePrivate, &["default"]),
        (
            "static /* c */ final\n public",
            Visibility::Public,
            &["static", "final"],
        ),
    ] {
        let text = format!("class C {{ {written} void m() {{}} }}");
        let members = class(&text).members;
        let [vlie_item_tree::MemberItem::Method(m)] = &members[..] else {
            panic!("one method in {text:?}: {members:?}");
        };
        assert_eq!(access(m.visibility), access(visibility), "{text}");
        assert_eq!(words(m.modifiers), expected, "{text}");
    }
}

#[test]
fn a_repeated_modifier_is_one() {
    check_headers(&[
        ("final final class C {}", "final class C"),
        ("public public class C {}", "public class C"),
        ("sealed sealed class C {}", "sealed class C"),
    ]);
}

#[test]
fn sealed_and_non_sealed_are_different_modifiers() {
    check_headers(&[
        ("sealed class C permits D {}", "sealed class C permits D"),
        ("non-sealed class C {}", "non-sealed class C"),
        ("public non-sealed class C {}", "public non-sealed class C"),
        (
            "non-sealed abstract class C {}",
            "abstract non-sealed class C",
        ),
        ("class sealed {}", "class sealed"),
    ]);
    // With a space inside, `non-sealed` is no modifier, nor is its `sealed`.
    for text in ["non -sealed class C {}", "non- sealed class C {}"] {
        let tree = super::tree(text);
        for c in super::top_classes(&tree) {
            assert!(
                !c.modifiers
                    .contains(Modifiers::NON_SEALED | Modifiers::SEALED),
                "{text}: {c:?}"
            );
        }
    }
}

#[test]
fn a_deprecated_tag_before_the_declaration_marks_it() {
    check_headers(&[
        ("/** @deprecated use D */ class C {}", "deprecated class C"),
        (
            "/** @deprecated */ public final class C {}",
            "public final deprecated class C",
        ),
        ("/** see D */ class C {}", "class C"),
        ("/* @deprecated */ class C {}", "class C"),
        ("class C { /** @deprecated */ int f; }", "class C"),
    ]);
    super::check_members(&[(
        "class C { /** @deprecated */ int f; /** @deprecated */ void m() {} /** @deprecated */ C() {} int g; }",
        &[
            "deprecated int f",
            "deprecated void m() {}",
            "deprecated new()",
            "int g",
        ],
    )]);
}

/// The annotations `written` puts on a class.
fn annotations(written: &str) -> Box<[Annotation]> {
    class(&format!("{written} class C {{}}")).annotations
}

#[test]
fn an_annotation_keeps_its_written_path() {
    for (written, expected) in [
        ("@A", "@A"),
        ("@A()", "@A"),
        ("@p.q.A", "@p.q.A"),
        ("@A @A", "@A @A"),
        ("@ A", "@A"),
        ("@p . /* c */ A", "@p.A"),
        ("public @A final @B", "@A @B"),
    ] {
        let found = annotations(written);
        assert_eq!(annotated_by(&found), expected, "{written}");
        assert!(found.iter().all(|a| a.use_site.is_none()), "{written}");
    }
    assert!(annotations("@A")[0].qualifier.is_none());
}

#[test]
fn an_annotation_without_a_name_is_none() {
    for text in ["class C { @ int f; }", "class C { @() int f; }"] {
        for c in super::top_classes(&super::tree(text)) {
            for line in super::lines(&c.members) {
                assert!(!line.contains('@'), "{text}: {line}");
            }
        }
    }
}

/// One argument as `name = value`, where the value is rendered by what was
/// read of it, `_` when nothing was.
fn argument(a: &AnnotationArgument) -> String {
    let mut read = Vec::new();
    if let Some(path) = &a.class_literal {
        let path: Vec<&str> = path.iter().map(|n| n.as_str()).collect();
        read.push(format!("class {}", path.join(".")));
    }
    if let Some(constant) = &a.enum_constant {
        read.push(format!("constant {}", constant.as_str()));
    }
    if let Some(value) = a.boolean {
        read.push(value.to_string());
    }
    if let Some(number) = &a.number {
        read.push(format!("number {number}"));
    }
    if let Some(text) = &a.string_value {
        read.push(format!("{text:?}"));
    }
    if let Some(elements) = &a.elements {
        let elements: Vec<String> = elements.iter().map(argument).collect();
        read.push(format!("{{{}}}", elements.join(", ")));
    }
    if let Some(inner) = &a.annotation {
        read.push(annotation(inner));
    }
    assert!(read.len() < 2, "a value has one shape: {a:?}");
    let value = read.pop().unwrap_or_else(|| "_".to_owned());
    match &a.name {
        Some(name) => format!("{} = {value}", name.as_str()),
        None => value,
    }
}

fn annotation(a: &Annotation) -> String {
    let arguments: Vec<String> = a.arguments.iter().map(argument).collect();
    format!(
        "{}({})",
        annotated_by(std::slice::from_ref(a)),
        arguments.join(", ")
    )
}

/// Checks the arguments of `@A(written)`.
#[track_caller]
fn check_arguments(cases: &[(&str, &str)]) {
    for (written, expected) in cases {
        let found = annotations(&format!("@A({written})"));
        assert_eq!(found.len(), 1, "{written}: {found:?}");
        assert_eq!(
            annotation(&found[0]),
            format!("@A({expected})"),
            "{written}"
        );
    }
}

#[test]
fn an_element_value_is_read_by_its_shape() {
    check_arguments(&[
        ("", ""),
        ("true", "true"),
        ("false", "false"),
        ("x = true, y = false", "x = true, y = false"),
        ("1", "number 1"),
        ("\"a b\"", "\"a b\""),
        ("x = HIGH", "x = constant HIGH"),
        ("x = Level.HIGH", "x = constant HIGH"),
        ("p.q.Level.HIGH", "constant HIGH"),
        ("String.class", "class String"),
        ("x = a.b.Foo.class", "x = class a.b.Foo"),
        ("x = @B", "x = @B()"),
        ("@p.B(y = 1)", "@p.B(y = number 1)"),
    ]);
}

#[test]
fn a_class_literal_that_no_path_names_is_unread() {
    check_arguments(&[
        ("int.class", "_"),
        ("void.class", "_"),
        ("String[].class", "_"),
        ("a.B[][].class", "_"),
        ("int[].class", "_"),
    ]);
}

#[test]
fn a_value_that_needs_evaluation_is_unread() {
    check_arguments(&[
        ("1 + 2", "_"),
        ("\"a\" + \"b\"", "_"),
        ("!true", "_"),
        ("(HIGH)", "_"),
        ("level().HIGH", "_"),
        ("level()", "_"),
        ("b ? 1 : 2", "_"),
        ("'c'", "_"),
        ("null", "_"),
        ("(int) 1L", "_"),
    ]);
}

#[test]
fn an_array_initializer_keeps_each_element() {
    check_arguments(&[
        ("{}", "{}"),
        ("x = {}", "x = {}"),
        ("{\"m\", \"_\"}", "{\"m\", \"_\"}"),
        ("{1, }", "{number 1}"),
        (
            "x = {A.class, B.C, true, @D(1)}, y = 2",
            "x = {class A, constant C, true, @D(number 1)}, y = number 2",
        ),
        // One value without braces is no array initializer.
        ("x = \"m\"", "x = \"m\""),
    ]);
}

#[test]
fn a_missing_value_keeps_the_name() {
    check_arguments(&[
        ("x = ", "x = _"),
        ("x = , y = 1", "x = _, y = number 1"),
        // `Level.` names no constant yet.
        ("x = Level.", "x = _"),
    ]);
}

#[test]
fn a_string_value_is_the_text_the_literal_denotes() {
    // JLS 3.3, 3.10.5 to 3.10.7. A `\u` escape is translated before the
    // literal is read, so `\u005cn` is a line feed.
    for (literal, expected) in [
        (r#""""#, Some("")),
        (r#""a\tb\n\\\"\'""#, Some("a\tb\n\\\"'")),
        (r#""\b\f\r\s""#, Some("\u{8}\u{c}\r ")),
        (r#""\101\7\0008\477""#, Some("A\u{7}\u{0}8'7")),
        (r#""\u0041\uu0042""#, Some("AB")),
        (r#""\u005cn""#, Some("\n")),
        (r#""\ud83d\ude00""#, Some("\u{1f600}")),
        // Half a pair is a value no text holds.
        (r#""\ud83d""#, None),
        (
            "\"\"\"\n      a\\tb\n        c\n      \"\"\"",
            Some("a\tb\n  c\n"),
        ),
        ("\"\"\"\n      a \\\n      b\"\"\"", Some("a b")),
    ] {
        let found = annotations(&format!("@A({literal})"));
        assert_eq!(found[0].first_string_arg(), expected, "{literal}");
    }
}

#[test]
fn a_broken_annotation_leaves_the_declaration_standing() {
    for text in [
        "@A( class C { int f; }",
        "@A(x = ) class C { int f; }",
        "@A(1 class C { int f; }",
        "@A(\"a class C {\n int f; }",
        "@A({1, class C { int f; }",
        "@A. class C { int f; }",
    ] {
        let tree = super::tree(text);
        for c in super::top_classes(&tree) {
            assert!(c.annotations.len() <= 1, "{text}: {c:?}");
            for line in super::lines(&c.members) {
                assert_eq!(line, "int f", "{text}");
            }
        }
    }
}
