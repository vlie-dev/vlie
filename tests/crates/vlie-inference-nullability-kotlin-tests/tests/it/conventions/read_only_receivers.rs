// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An access of a collection whose annotation leaves it the read-only
//! interface of Kotlin.

use super::Target::{Extension, Member, OfFacade, Overload};
use super::{Access, assert_reports};

const LIST: &str = "@Unmodifiable j.List<String>";
const MAP: &str = "@Unmodifiable j.Map<String,Int>";

/// Assert that the member `name` of `owner` needs the mutable interface
/// `mutable` of a receiver, and that `silent` ones are in the read-only too.
fn assert_members(
    receiver: &str,
    mutable: &str,
    refused: &[(&str, &str, usize)],
    silent: &[(&str, &str, usize)],
) {
    let reports = |&(owner, name, arity): &(&str, &str, usize)| {
        let source = format!("x.{name}()");
        Access::of(&source, receiver, Member(owner, name, arity)).reports()
    };
    for member in refused {
        let [report] = &reports(member)[..] else {
            panic!("one report for {member:?} on `{receiver}`");
        };
        assert!(
            report.starts_with("mutability `x` ")
                && report.ends_with(&format!(" / kotlin.collections.{mutable}")),
            "{member:?} on `{receiver}`: {report}"
        );
    }
    for member in silent {
        assert_eq!(reports(member), [""; 0], "{member:?} on `{receiver}`");
    }
}

#[test]
fn a_mutating_member_is_reported_with_both_collection_types() {
    assert_reports(&[
        (
            Access::of("x.add(1)", LIST, Member("j.Collection", "add", 1)),
            &["mutability `x` List<String>! / kotlin.collections.MutableList"],
        ),
        (
            Access::of("x.put(1, 1)", MAP, Member("j.Map", "put", 2)),
            &["mutability `x` Map<String, Int>! / kotlin.collections.MutableMap"],
        ),
    ]);
}

#[test]
fn members_of_a_list_are_reported_when_the_read_only_list_lacks_them() {
    assert_members(
        LIST,
        "MutableList",
        &[
            ("j.Collection", "add", 1),
            ("j.List", "add", 2),
            ("j.List", "set", 2),
            ("j.List", "remove", 1),
            ("j.List", "addFirst", 1),
            ("j.Collection", "remove", 1),
            ("j.Collection", "clear", 0),
            ("MutableList", "removeAt", 1),
        ],
        &[
            ("j.List", "get", 1),
            // Of the superinterfaces.
            ("j.Collection", "size", 0),
            ("Collection", "isEmpty", 0),
            ("j.Iterable", "iterator", 0),
            // Both overloads.
            ("List", "listIterator", 0),
            ("List", "listIterator", 1),
            ("List", "subList", 2),
            // Shown of the Java class, though Kotlin declares none.
            ("j.Collection", "stream", 0),
            // Of every class.
            ("Object", "toString", 0),
            ("Any", "hashCode", 0),
            ("Any", "equals", 1),
        ],
    );
}

#[test]
fn an_overload_with_another_number_of_parameters_is_not_the_read_only_one() {
    // `List.get(Int)` is no reason to take a `get` of two parameters.
    let library = "interface MutableBox<E> { fun get(a: Int, b: Int): E; fun size(a: Int) }";
    for (name, arity, expected) in [("get", 2, 1), ("size", 1, 1)] {
        let source = format!("x.{name}()");
        let access = Access::of(&source, LIST, Member("MutableBox", name, arity));
        assert_eq!(
            access.with_library(library).reports().len(),
            expected,
            "`{name}` with {arity} parameters"
        );
    }
}

#[test]
fn members_of_the_other_collections_are_reported_when_the_read_only_one_lacks_them() {
    assert_members(
        MAP,
        "MutableMap",
        &[("j.Map", "put", 2), ("j.Map", "replaceAll", 1)],
        &[
            ("j.Map", "get", 1),
            ("j.Map", "getOrDefault", 2),
            ("Map", "size", 0),
        ],
    );
    assert_members(
        "@Unmodifiable j.Set<String>",
        "MutableSet",
        &[("j.Collection", "add", 1)],
        &[("j.Collection", "size", 0)],
    );
    assert_members(
        "@Unmodifiable j.Collection<String>",
        "MutableCollection",
        &[("j.Collection", "remove", 1)],
        &[("j.Collection", "stream", 0), ("j.Iterable", "iterator", 0)],
    );
    assert_members(
        "@Unmodifiable j.Iterator<String>",
        "MutableIterator",
        &[("j.Iterator", "remove", 0)],
        &[
            ("j.Iterator", "next", 0),
            ("j.Iterator", "hasNext", 0),
            ("j.Iterator", "forEachRemaining", 1),
        ],
    );
    assert_members(
        "@Unmodifiable j.ListIterator<String>",
        "MutableListIterator",
        &[("j.ListIterator", "set", 1), ("j.Iterator", "remove", 0)],
        &[("j.ListIterator", "previous", 0), ("j.Iterator", "next", 0)],
    );
}

#[test]
fn an_iterable_lacks_only_what_its_mutable_interface_adds() {
    // The mutable one adds no member of its own, so an extension shows it.
    let report = |declaration| {
        Access::of(
            "x.ext()",
            "@Unmodifiable j.Iterable<String>",
            Extension("ext"),
        )
        .with(declaration)
        .reports()
    };
    assert_eq!(
        report("fun MutableIterable<String>.ext() {}"),
        ["type `x` Iterable<String>! / MutableIterable<String>"]
    );
    assert!(report("fun Iterable<String>.ext() {}").is_empty());
}

#[test]
fn a_collection_that_was_mutable_in_kotlin_is_reported_as_one_of_java_is() {
    assert_reports(&[(
        Access::of(
            "x.add(1)",
            "@Unmodifiable MutableList<String>",
            Member("MutableCollection", "add", 1),
        ),
        &["mutability `x` List<String>! / kotlin.collections.MutableList"],
    )]);
}

#[test]
fn a_collection_without_such_an_annotation_is_not_reported() {
    let add = Member("j.Collection", "add", 1);
    for receiver in [
        "j.List<String>!",
        "@NotNull j.List<String>",
        "j.List<@Nullable String>!",
        // Its elements are read-only, not itself.
        "j.List<@Unmodifiable j.List<String>>!",
        "List<String>",
    ] {
        assert!(
            Access::of("x.add(1)", receiver, add).reports().is_empty(),
            "`{receiver}`"
        );
    }
}

#[test]
fn a_nullable_read_only_receiver_lacks_a_member_for_both_reasons() {
    let both = "@Nullable @Unmodifiable j.List<String>";
    assert_reports(&[
        (
            Access::of("x.add(1)", both, Member("j.Collection", "add", 1)),
            &[
                "null `x` List<String>?",
                "mutability `x` List<String>? / kotlin.collections.MutableList",
            ],
        ),
        (
            Access::of("x.get(0)", both, Member("j.List", "get", 1)),
            &["null `x` List<String>?"],
        ),
        // `?.` handles the null alone.
        (
            Access::of("x?.add(1)", both, Member("j.Collection", "add", 1)),
            &["mutability `x` List<String> / kotlin.collections.MutableList"],
        ),
        (
            Access::of("x?.get(0)", both, Member("j.List", "get", 1)),
            &[],
        ),
    ]);
}

#[test]
fn an_extension_of_a_mutable_collection_refuses_a_read_only_receiver() {
    for (what, declaration, target, expected) in [
        (
            "of the same interface",
            "fun MutableList<String>.ext() {}",
            Extension("ext"),
            "MutableList<String>",
        ),
        (
            "of a superinterface",
            "fun MutableCollection<String>.ext() {}",
            Extension("ext"),
            "MutableCollection<String>",
        ),
        (
            "of one that takes null",
            "fun MutableList<String>?.ext() {}",
            Extension("ext"),
            "MutableList<String>?",
        ),
        (
            "of its own element type",
            "fun <T> MutableList<T>.ext() {}",
            Extension("ext"),
            "MutableList<String>",
        ),
        (
            "of elements it consumes",
            "fun <T> MutableCollection<in T>.ext() {}",
            Extension("ext"),
            "MutableCollection<in String>",
        ),
        (
            "a property",
            "val MutableList<String>.ext: Int get() = 1",
            OfFacade("ext"),
            "MutableList<String>",
        ),
    ] {
        let access = Access::of("x.ext()", LIST, target).with(declaration);
        assert_eq!(
            access.reports(),
            [format!("type `x` List<String>! / {expected}")],
            "{what}: `{declaration}`"
        );
    }
}

#[test]
fn the_expected_type_has_the_elements_of_the_receiver() {
    let platform = "@Unmodifiable j.List<String!>";
    let on = |declaration| Access::of("x.ext()", platform, Extension("ext")).with(declaration);
    assert_reports(&[
        (
            on("fun <T> MutableCollection<T>.ext() {}"),
            &["type `x` List<String!>! / MutableCollection<String!>"],
        ),
        (
            on("fun <T> MutableCollection<in T>.ext() {}"),
            &["type `x` List<String!>! / MutableCollection<in String!>"],
        ),
    ]);
}

#[test]
fn an_extension_that_only_reads_takes_a_read_only_receiver() {
    for (declaration, target) in [
        ("fun List<String>.ext() {}", Extension("ext")),
        ("fun <T> Collection<T>.ext() {}", Extension("ext")),
        ("val List<String>.ext: Int get() = 1", OfFacade("ext")),
        ("fun Any.ext() {}", Extension("ext")),
        ("fun <T> T.ext() {}", Extension("ext")),
        // Its bound is checked with the type the annotation isn't applied to.
        ("fun <L : MutableList<String>> L.ext() {}", Extension("ext")),
    ] {
        let access = Access::of("x.ext()", LIST, target).with(declaration);
        assert!(access.reports().is_empty(), "`{declaration}`");
    }
}

#[test]
fn an_extension_refuses_a_nullable_read_only_receiver_once() {
    let both = "@Nullable @Unmodifiable j.List<String>";
    let on = |source, declaration| Access::of(source, both, Extension("ext")).with(declaration);
    assert_reports(&[
        (
            on("x.ext()", "fun MutableList<String>.ext() {}"),
            &["null `x` List<String>?"],
        ),
        (
            on("x.ext()", "fun List<String>.ext() {}"),
            &["null `x` List<String>?"],
        ),
        // The extension accepts null and rejects the read-only collection.
        (
            on("x.ext()", "fun MutableList<String>?.ext() {}"),
            &["type `x` List<String>? / MutableList<String>?"],
        ),
        (
            on("x?.ext()", "fun MutableList<String>.ext() {}"),
            &["type `x` List<String> / MutableList<String>"],
        ),
        (on("x?.ext()", "fun List<String>.ext() {}"), &[]),
        (on("x.ext()", "fun List<String>?.ext() {}"), &[]),
    ]);
    on("x.ext()", "fun MutableList<String>?.ext() {}").inspect_reports(|ctx| {
        let [diagnostic] = ctx.in_progress.diagnostics.as_slice() else {
            panic!("expected one warning");
        };
        assert_eq!(
            diagnostic.counterpart(),
            vlie_diagnostics::DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations
                .counterpart()
        );
    });
}

#[test]
fn a_read_only_overload_of_the_standard_library_is_selected_instead() {
    let as_reversed = "fun <T> MutableList<T>.asReversed(): MutableList<T> = this
        fun <T> List<T>.asReversed(): List<T> = this";
    let sort = "fun <T> MutableList<T>.sort() {}";
    let on = |source, target| Access::of(source, LIST, target);
    assert_reports(&[
        (
            on("x.asReversed()", Extension("asReversed")).with_library(as_reversed),
            &[],
        ),
        (
            on("x.asReversed()", OfFacade("asReversed")).with_library(as_reversed),
            &[],
        ),
        (
            on("x.asReversed()", Overload("asReversed")).with_library(as_reversed),
            &[],
        ),
        (
            on("x.sort()", Extension("sort")).with_library(sort),
            &["type `x` List<String>! / MutableList<String>"],
        ),
    ]);
}

#[test]
fn a_read_only_overload_has_to_take_the_whole_receiver() {
    let library = "fun <T> MutableList<T>.ext() {}
        fun <T> List<T>.ext() {}";
    let lenient = "fun <T> MutableList<T>.ext() {}
        fun <T> List<T>?.ext() {}";
    let both = Access::of(
        "x.ext()",
        "@Nullable @Unmodifiable j.List<String>",
        Extension("ext"),
    );
    assert_reports(&[
        (both.with_library(library), &["null `x` List<String>?"]),
        (both.with_library(lenient), &[]),
    ]);
}

#[test]
fn an_overload_outside_of_the_standard_library_changes_nothing() {
    let mutable = "fun MutableList<String>.ext() {}";
    let read_only = "fun List<String>.ext() {}";
    let two = format!("{mutable}\n{read_only}");
    let refused: &[&str] = &["type `x` List<String>! / MutableList<String>"];
    let on = |target| Access::of("x.ext()", LIST, target);
    assert_reports(&[
        (on(Extension("ext")).with(&two), refused),
        // The library has one, and the call selects the other.
        (
            on(Overload("ext")).with(mutable).with_library(read_only),
            refused,
        ),
        // The call selects the library's, and the other reads only.
        (
            on(Extension("ext")).with(read_only).with_library(mutable),
            refused,
        ),
    ]);
}
