// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An extension whose receiver type has arguments, which the elements of the
//! receiver have to fit as those of an argument do.

use vlie_diagnostics::DiagnosticKind;

use super::Target::{Extension, Member, OfFacade};
use super::{Access, assert_reports};

const ELEMENTS: &str = "j.List<@Nullable String>!";

#[test]
fn nullable_elements_are_reported_where_an_extension_expects_others() {
    for (declaration, expected) in [
        ("fun List<String>.ext() {}", "List<String>"),
        ("fun Collection<Any>.ext() {}", "Collection<Any>"),
        ("fun MutableList<String>.ext() {}", "MutableList<String>"),
        ("fun List<String>?.ext() {}", "List<String>?"),
    ] {
        let access = Access::of("x.ext()", ELEMENTS, Extension("ext")).with(declaration);
        assert_eq!(
            access.reports(),
            [format!("type `x` List<String?>! / {expected}")],
            "`{declaration}`"
        );
    }
    let property =
        Access::of("x.ext", ELEMENTS, OfFacade("ext")).with("val List<String>.ext: Int get() = 1");
    assert_eq!(
        property.reports(),
        ["type `x` List<String?>! / List<String>"],
        "a property"
    );
}

#[test]
fn the_outer_nullability_must_mismatch_for_a_nullable_receiver_warning() {
    let nullable = "fun List<String>?.ext() {}";
    let non_null = "fun List<String>.ext() {}";
    let on =
        |receiver, declaration| Access::of("x.ext()", receiver, Extension("ext")).with(declaration);
    assert_reports(&[
        (
            on("j.List<@Nullable String>?", nullable),
            &["type `x` List<String?>? / List<String>?"],
        ),
        (
            on("@Nullable j.List<@Nullable String>", nullable),
            &["type `x` List<String?>? / List<String>?"],
        ),
        (
            on("@Nullable j.List<@Nullable String>", non_null),
            &["null `x` List<String?>?"],
        ),
        (
            on("arg j.List<@Nullable String>", nullable),
            &["argument `x` List<String?>? / List<String>?"],
        ),
        (
            on("j.List<@Nullable String>?", "fun List<String?>?.ext() {}"),
            &[],
        ),
        (on("j.List<@Nullable String>?", non_null), &[]),
        (
            Access::of("x.ext", "j.List<@Nullable String>?", OfFacade("ext"))
                .with("val List<String>?.ext: Int get() = 1"),
            &["type `x` List<String?>? / List<String>?"],
        ),
    ]);
}

#[test]
fn nested_receiver_mismatch_keeps_its_compiler_counterpart() {
    use DiagnosticKind::{
        KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava as Argument,
        KReceiverNullabilityMismatchBasedOnJavaAnnotations as Receiver,
        KTypeMismatchBasedOnJavaAnnotations as TypeMismatch,
    };
    let nullable = "fun List<String>?.ext() {}";
    let not_null = "fun List<String>.ext() {}";
    let on = |source, receiver, declaration| {
        Access::of(source, receiver, Extension("ext")).with(declaration)
    };
    for (access, kind, counterpart) in [
        (
            on("x.ext()", "@Nullable j.List<@Nullable String>", nullable),
            TypeMismatch,
            Receiver,
        ),
        (
            on("x.ext()", "j.List<@Nullable String>?", nullable),
            TypeMismatch,
            Receiver,
        ),
        (
            on("x.ext()", "@Nullable j.List<@Nullable String>", not_null),
            Receiver,
            Receiver,
        ),
        (
            on("x.ext()", ELEMENTS, nullable),
            TypeMismatch,
            TypeMismatch,
        ),
        (
            on("x?.ext()", "@Nullable j.List<@Nullable String>", not_null),
            TypeMismatch,
            TypeMismatch,
        ),
        (
            on("x.ext()", "arg j.List<@Nullable String>", nullable),
            Argument,
            Argument,
        ),
        (
            Access::of("x.ext", "j.List<@Nullable String>?", OfFacade("ext"))
                .with("val List<String>?.ext: Int get() = 1"),
            TypeMismatch,
            Receiver,
        ),
    ] {
        access.inspect_reports(|ctx| {
            let [diagnostic] = ctx.in_progress.diagnostics.as_slice() else {
                panic!(
                    "expected one warning, got {:?}",
                    ctx.in_progress.diagnostics
                );
            };
            assert_eq!(diagnostic.kind, kind);
            assert_eq!(diagnostic.counterpart(), counterpart.counterpart());
            let key = Receiver.counterpart();
            let vlie_diagnostics::Counterpart::Kotlinc([name]) = key else {
                panic!("receiver warning has one compiler name");
            };
            assert_eq!(
                diagnostic.suppressed_by_kotlinc_or_code(name, kind.default_severity()),
                counterpart == Receiver
            );
        });
    }
}

#[test]
fn elements_an_extension_takes_are_not_reported() {
    for declaration in [
        "fun List<String?>.ext() {}",
        "fun MutableList<String?>.ext() {}",
        "fun List<*>.ext() {}",
        "fun Any.ext() {}",
        // Inferred from the receiver.
        "fun <T> List<T>.ext() {}",
        "fun <T : Any> List<T>.ext() {}",
        "fun <T> List<T>.ext(other: T) {}",
        "fun <L : List<String>> L.ext() {}",
    ] {
        let access = Access::of("x.ext()", ELEMENTS, Extension("ext")).with(declaration);
        assert_eq!(access.reports(), [""; 0], "`{declaration}`");
    }
}

#[test]
fn a_written_type_argument_is_what_the_elements_have_to_be() {
    let generic = "fun <T> List<T>.ext() {}";
    let on = |source, receiver| Access::of(source, receiver, Extension("ext")).with(generic);
    assert_reports(&[
        (
            on("x.ext<String>()", ELEMENTS),
            &["type `x` List<String?>! / List<String>"],
        ),
        (on("x.ext<String?>()", ELEMENTS), &[]),
        (
            on(
                "x.ext<List<String>>()",
                "j.List<j.List<@Nullable String>!>!",
            ),
            &["type `x` List<List<String?>!>! / List<List<String>>"],
        ),
        // What it names doesn't resolve.
        (on("x.ext<Missing>()", ELEMENTS), &[]),
    ]);
}

#[test]
fn a_safe_call_still_checks_the_elements() {
    let strings = "fun List<String>.ext() {}";
    assert_reports(&[
        (
            Access::of("x?.ext()", ELEMENTS, Extension("ext")).with(strings),
            &["type `x` List<String?> / List<String>"],
        ),
        (
            Access::of(
                "x?.ext()",
                "@Nullable j.List<@Nullable String>",
                Extension("ext"),
            )
            .with(strings),
            &["type `x` List<String?> / List<String>"],
        ),
    ]);
}

#[test]
fn a_member_reads_no_elements_of_its_receiver() {
    assert_reports(&[
        (
            Access::of("x.get(0)", ELEMENTS, Member("j.List", "get", 1)),
            &[],
        ),
        (
            Access::of("x.add(1)", ELEMENTS, Member("j.Collection", "add", 1)),
            &[],
        ),
    ]);
}

#[test]
fn an_extension_of_the_collections_package_is_judged_by_its_class_alone() {
    // kotlinc compares the star projections of the receiver types there.
    let strings = "fun List<String>.ext() {}";
    let on = |receiver| Access::of("x.ext()", receiver, Extension("ext"));
    assert_reports(&[
        (on(ELEMENTS).with_library(strings), &[]),
        (
            on(ELEMENTS).with(strings),
            &["type `x` List<String?>! / List<String>"],
        ),
        (
            on("@Nullable j.List<@Nullable String>").with_library(strings),
            &["null `x` List<String?>?"],
        ),
    ]);
}

#[test]
fn a_receiver_that_mismatches_without_the_annotation_is_not_reported() {
    // The call is an error of another check.
    let access = Access::of("x.ext()", "@Nullable Int", Extension("ext"));
    assert_eq!(access.with("fun String.ext() {}").reports(), [""; 0]);
}
