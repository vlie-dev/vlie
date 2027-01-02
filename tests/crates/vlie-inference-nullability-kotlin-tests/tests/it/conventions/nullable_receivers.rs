// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An access of a member or an extension whose receiver an annotation or an
//! explicit type argument makes nullable.

use super::Target::{Extension, Member, Nothing, OfFacade};
use super::{Access, assert_reports};

const NULLABLE: &str = "@Nullable String";
const NULL: &[&str] = &["null `x` String?"];

#[test]
fn each_member_of_a_receiver_annotated_as_nullable_is_reported() {
    // Not even the members of `Any` take null: only `Any?.toString()` does,
    // and a member is preferred to an extension.
    for (source, target) in [
        ("x.length", Member("String", "length", 0)),
        ("x.toString()", Member("Any", "toString", 0)),
        ("x.hashCode()", Member("Any", "hashCode", 0)),
        ("x.equals(1)", Member("Any", "equals", 1)),
    ] {
        assert_eq!(
            Access::of(source, NULLABLE, target).reports(),
            NULL,
            "`{source}`"
        );
    }
}

#[test]
fn the_reported_type_is_the_receiver_as_the_annotation_reads_it() {
    assert_reports(&[
        (
            Access::of(
                "x.get(0)",
                "@Nullable j.List<String!>",
                Member("j.List", "get", 1),
            ),
            &["null `x` List<String!>?"],
        ),
        (
            Access::of(
                "x.get(0)",
                "@Nullable j.List<@Nullable String>",
                Member("j.List", "get", 1),
            ),
            &["null `x` List<String?>?"],
        ),
        (
            Access::of("x.plus(1)", "@Nullable Int", Member("Int", "plus", 1)),
            &["null `x` Int?"],
        ),
    ]);
}

#[test]
fn a_receiver_that_takes_no_null_from_an_annotation_is_not_reported() {
    let length = Member("String", "length", 0);
    for (what, receiver) in [
        ("a platform type", "String!"),
        ("a non-null type", "String"),
        ("a type annotated as non-null", "@NotNull String"),
        // An error of another check.
        ("a type nullable by itself", "String?"),
    ] {
        assert!(
            Access::of("x.length", receiver, length)
                .reports()
                .is_empty(),
            "{what}"
        );
    }
    let get = Member("j.List", "get", 1);
    for receiver in ["j.List<@Nullable String>!", "j.List<@Nullable String>?"] {
        assert!(
            Access::of("x.get(0)", receiver, get).reports().is_empty(),
            "nullable elements of `{receiver}`"
        );
    }
}

#[test]
fn a_safe_call_takes_a_nullable_receiver() {
    assert_reports(&[
        (
            Access::of("x?.length", NULLABLE, Member("String", "length", 0)),
            &[],
        ),
        (
            Access::of("x?.toString()", NULLABLE, Member("Any", "toString", 0)),
            &[],
        ),
        (
            Access::of("x?.ext()", NULLABLE, Extension("ext")).with("fun String.ext() {}"),
            &[],
        ),
        (
            Access::of("x?.length", "arg String", Member("String", "length", 0)),
            &[],
        ),
    ]);
}

#[test]
fn an_access_that_selects_nothing_is_not_reported() {
    assert_reports(&[
        (Access::of("x.missing()", NULLABLE, Nothing("missing")), &[]),
        (
            Access::of("x.add(1)", "@Unmodifiable j.List<String>", Nothing("add")),
            &[],
        ),
    ]);
}

#[test]
fn a_receiver_with_an_unresolved_class_is_not_reported() {
    assert_reports(&[(
        Access::of(
            "x.size()",
            "@Nullable j.List<error>",
            Member("j.List", "get", 1),
        ),
        &[],
    )]);
}

#[test]
fn an_explicit_type_argument_is_named_with_the_type_it_has_to_be() {
    assert_reports(&[
        (
            Access::of("x.length", "arg String", Member("String", "length", 0)),
            &["argument `x` String? / String"],
        ),
        (
            Access::of("x.get(0)", "arg j.List<String>", Member("j.List", "get", 1)),
            &["argument `x` List<String>? / List<String>"],
        ),
        (
            Access::of("x.ext()", "arg String", Extension("ext")).with("fun String.ext() {}"),
            &["argument `x` String? / String"],
        ),
        (
            Access::of("x.ext()", "arg String", Extension("ext")).with("fun Any.ext() {}"),
            &["argument `x` String? / Any"],
        ),
        // An argument inside the receiver's type isn't the receiver's own.
        (
            Access::of(
                "x.get(0)",
                "@Nullable j.List<arg String>",
                Member("j.List", "get", 1),
            ),
            &["null `x` List<String?>?"],
        ),
    ]);
}

#[test]
fn an_extension_of_a_non_null_type_refuses_a_nullable_receiver() {
    for (what, declaration, target) in [
        ("a function", "fun String.ext() {}", Extension("ext")),
        (
            "a function of its class",
            "fun String.ext() {}",
            OfFacade("ext"),
        ),
        (
            "a function of a superclass",
            "fun CharSequence.ext() {}",
            Extension("ext"),
        ),
        (
            "a property",
            "val String.ext: Int get() = 1",
            OfFacade("ext"),
        ),
        (
            "a property of a superclass",
            "val Any.ext: Int get() = 1",
            OfFacade("ext"),
        ),
    ] {
        let source = match target {
            Extension(_) => "x.ext()",
            _ => "x.ext",
        };
        let access = Access::of(source, NULLABLE, target).with(declaration);
        assert_eq!(access.reports(), NULL, "{what}: `{declaration}`");
    }
}

#[test]
fn an_extension_of_a_nullable_type_takes_a_nullable_receiver() {
    for (declaration, target) in [
        ("fun String?.ext() {}", Extension("ext")),
        ("fun String?.ext() {}", OfFacade("ext")),
        ("fun Any?.ext() {}", Extension("ext")),
        ("val String?.ext: Int get() = 1", OfFacade("ext")),
        ("val Any?.ext: Int get() = 1", OfFacade("ext")),
        ("fun <T> T?.ext() {}", Extension("ext")),
    ] {
        for receiver in [NULLABLE, "arg String"] {
            let access = Access::of("x.ext()", receiver, target).with(declaration);
            assert!(
                access.reports().is_empty(),
                "`{declaration}` on `{receiver}`"
            );
        }
    }
}

#[test]
fn an_extension_of_its_own_type_parameter_is_inferred_for_any_receiver() {
    // kotlinc infers the platform type for `T`, which its bounds admit.
    for declaration in [
        "fun <T> T.ext() {}",
        "fun <T : Any> T.ext() {}",
        "fun <T : CharSequence> T.ext() {}",
        "fun <T> (T & Any).ext() {}",
    ] {
        for receiver in [NULLABLE, "arg String", "@NotNull String"] {
            let access = Access::of("x.ext()", receiver, Extension("ext")).with(declaration);
            assert!(
                access.reports().is_empty(),
                "`{declaration}` on `{receiver}`"
            );
        }
    }
}

#[test]
fn a_written_type_argument_decides_whether_a_type_parameter_takes_null() {
    for (what, declaration, source, expected) in [
        (
            "the class of the receiver",
            "fun <T> T.ext() {}",
            "x.ext<String>()",
            NULL,
        ),
        ("a superclass", "fun <T> T.ext() {}", "x.ext<Any>()", NULL),
        (
            "the bound of the parameter",
            "fun <T : Any> T.ext() {}",
            "x.ext<String>()",
            NULL,
        ),
        (
            "a nullable type",
            "fun <T> T.ext() {}",
            "x.ext<String?>()",
            &[],
        ),
        (
            "the second parameter",
            "fun <R, T> T.ext() {}",
            "x.ext<String?, String>()",
            NULL,
        ),
        (
            "the first of two parameters",
            "fun <T, R> T.ext() {}",
            "x.ext<String?, String>()",
            &[],
        ),
        (
            "a definitely non-null parameter",
            "fun <T> (T & Any).ext() {}",
            "x.ext<String>()",
            NULL,
        ),
        (
            "a nullable type for a definitely non-null parameter",
            "fun <T> (T & Any).ext() {}",
            "x.ext<String?>()",
            NULL,
        ),
    ] {
        let access = Access::of(source, NULLABLE, Extension("ext")).with(declaration);
        assert_eq!(access.reports(), expected, "{what}: `{declaration}`");
    }
}

#[test]
fn an_extension_of_a_class_with_its_type_parameters_refuses_null() {
    let on_list = |declaration, source| {
        Access::of(source, "@Nullable j.List<String>", Extension("ext")).with(declaration)
    };
    assert_reports(&[
        (
            on_list("fun <T> List<T>.ext() {}", "x.ext()"),
            &["null `x` List<String>?"],
        ),
        (
            on_list("fun <T> List<T>.ext() {}", "x.ext<String>()"),
            &["null `x` List<String>?"],
        ),
        (on_list("fun <T> List<T>?.ext() {}", "x.ext()"), &[]),
        (
            Access::of("x.ext()", "arg j.List<String>", Extension("ext"))
                .with("fun <T> Collection<T>.ext() {}"),
            &["argument `x` List<String>? / Collection<String>"],
        ),
    ]);
}
