// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edits that shift, reuse or rebound the owner of a method type parameter.

use super::{assert_files_edit, assert_java_edit, assert_kotlin_edit};

const GENERIC_PRELUDE: &str = "class P { int v() { return 1; } } class Q {}";

fn generic_class(members: &str) -> String {
    format!("{GENERIC_PRELUDE} class A {{ {members} }}")
}

/// Inserting a member ahead of a generic method shifts the
/// `member_index` that keys its type-parameter owner, and removing it
/// shifts the key back. A caller reads the bound through the owner.
#[test]
fn generic_method_shifted_by_inserted_and_removed_member() {
    let plain =
        generic_class("<T extends P> T id(T t) { return t; } int f(P p) { return id(p).v(); }");
    let padded = generic_class(
        "void pad() {} <T extends P> T id(T t) { return t; } int f(P p) { return id(p).v(); }",
    );
    let (before, after) = assert_java_edit("generic method shifted by an insert", &plain, &padded);
    assert!(
        before
            .iter()
            .any(|s| s.contains("MethodTypeParams") && s.contains("member=0)")),
        "expected MethodTypeParams at member=0 before shift: {before:#?}"
    );
    assert!(
        after
            .iter()
            .any(|s| s.contains("MethodTypeParams") && s.contains("member=1)")),
        "expected MethodTypeParams at member=1 after shift: {after:#?}"
    );
    assert_java_edit("generic method shifted by a removal", &padded, &plain);
}

/// A same-named overload inserted ahead of a generic method takes over its
/// `(member_index, name)` slot, so the interned owner is the same one the
/// old method had, now with a different bound: a `type_decl` that
/// backdated across the edit would serve `P`'s members for `Q`'s bound.
#[test]
fn generic_method_slot_reused_by_same_named_overload() {
    let single =
        generic_class("<T extends P> T pick(T t) { return t; } int f(P p) { return pick(p).v(); }");
    let overloaded = generic_class(
        "<T extends Q> T pick(int tag, T t) { return t; } \
         <T extends P> T pick(T t) { return t; } \
         int f(P p) { return pick(p).v(); } \
         Q g(Q q) { return pick(1, q); }",
    );
    let (before, after) = assert_java_edit("overload takes the slot", &single, &overloaded);
    assert!(
        before
            .iter()
            .any(|s| s.contains("member=0) / pick #0") && s.contains("bounds=[P@")),
        "expected pick at member=0 bounded by P before overload: {before:#?}"
    );
    assert!(
        after
            .iter()
            .any(|s| s.contains("member=0) / pick #0") && s.contains("bounds=[Q@")),
        "expected pick at member=0 bounded by Q after overload: {after:#?}"
    );
    assert_java_edit("overload gives the slot back", &overloaded, &single);
}

/// Editing the bound in place keeps the owner's key and changes only what
/// it bounds: member access on the parameter and the check of an argument
/// against it both flip between clean and reported.
#[test]
fn generic_method_bound_changed() {
    let members = |bound: &str| {
        generic_class(&format!(
            "<T extends {bound}> int use(T t) {{ return t.v(); }} \
             <T extends {bound}> T id(T t) {{ return t; }} \
             P f(P p) {{ return id(p); }}"
        ))
    };
    let (before, after) = assert_java_edit("bound P to Q", &members("P"), &members("Q"));
    assert!(
        before
            .iter()
            .any(|s| s.contains("member=0) / use #0") && s.contains("bounds=[P@")),
        "expected use bounded by P before edit: {before:#?}"
    );
    assert!(
        after
            .iter()
            .any(|s| s.contains("member=0) / use #0") && s.contains("bounds=[Q@")),
        "expected use bounded by Q after edit: {after:#?}"
    );
    assert_java_edit("bound Q to P", &members("Q"), &members("P"));
}

/// The same bound edit seen by a caller in another file, which reads the
/// owner only through the other file's memoized declaration.
#[test]
fn generic_method_bound_changed_across_files() {
    let declaring = |bound: &str| {
        format!(
            "class P {{ int v() {{ return 1; }} }} class Q {{}} \
             class A {{ <T extends {bound}> T id(T t) {{ return t; }} }}"
        )
    };
    let caller = "class B { int f(P p) { return new A().id(p).v(); } }";
    let before_a = declaring("P");
    let after_a = declaring("Q");
    let (before, after) = assert_files_edit(
        "cross-file bound P to Q",
        &[("src/A.java", &before_a), ("src/B.java", caller)],
        &[("src/A.java", &after_a), ("src/B.java", caller)],
    );
    assert!(
        before
            .iter()
            .any(|s| s.contains("MethodTypeParams(src/A.java") && s.contains("bounds=[P@")),
        "expected cross-file MethodTypeParams bounded by P: {before:#?}"
    );
    assert!(
        after
            .iter()
            .any(|s| s.contains("MethodTypeParams(src/A.java") && s.contains("bounds=[Q@")),
        "expected cross-file MethodTypeParams bounded by Q: {after:#?}"
    );
    assert_files_edit(
        "cross-file bound Q to P",
        &[("src/A.java", &after_a), ("src/B.java", caller)],
        &[("src/A.java", &before_a), ("src/B.java", caller)],
    );
}

/// A method of a class declared inside a body has no item-tree location,
/// so its type parameters are owned by `InnerMethodTypeParams`, keyed by
/// the class's origin and the method's member index.
#[test]
fn inner_class_generic_method_shifted_and_bound_changed() {
    let local = |pad: &str, bound: &str| {
        format!(
            "{GENERIC_PRELUDE} class Host {{ int run(P p) {{ \
             class L {{ {pad} <T extends {bound}> int use(T t) {{ return t.v(); }} \
             <T extends {bound}> T id(T t) {{ return t; }} }} \
             return new L().id(p).v(); }} }}"
        )
    };
    let (before_local, after_local) = assert_java_edit(
        "local class method shifted",
        &local("", "P"),
        &local("void pad() {}", "P"),
    );
    assert!(
        before_local
            .iter()
            .any(|s| s.contains("InnerMethodTypeParams(Local(") && s.contains("member=0)")),
        "expected InnerMethodTypeParams(Local) at member=0: {before_local:#?}"
    );
    assert!(
        after_local
            .iter()
            .any(|s| s.contains("InnerMethodTypeParams(Local(") && s.contains("member=1)")),
        "expected InnerMethodTypeParams(Local) at member=1: {after_local:#?}"
    );
    let (before_local_bound, after_local_bound) = assert_java_edit(
        "local class method bound changed",
        &local("void pad() {}", "P"),
        &local("void pad() {}", "Q"),
    );
    assert!(
        before_local_bound.iter().any(|s| {
            s.contains("InnerMethodTypeParams(Local(")
                && s.contains("inner_bounds=Some(")
                && s.contains("\"P\"")
        }),
        "expected local class inner_bounds to contain P before edit: {before_local_bound:#?}"
    );
    assert!(
        after_local_bound.iter().any(|s| {
            s.contains("InnerMethodTypeParams(Local(")
                && s.contains("inner_bounds=Some(")
                && s.contains("\"Q\"")
        }),
        "expected local class inner_bounds to contain Q after edit: {after_local_bound:#?}"
    );
    let anonymous = |pad: &str, bound: &str| {
        format!(
            "{GENERIC_PRELUDE} class Host {{ int run(P p) {{ \
             return new Object() {{ {pad} <T extends {bound}> int use(T t) {{ return t.v(); }} \
             <T extends {bound}> T id(T t) {{ return t; }} }}.id(p).v(); }} }}"
        )
    };
    let (before_anon, after_anon) = assert_java_edit(
        "anonymous class method shifted",
        &anonymous("", "P"),
        &anonymous("void pad() {}", "P"),
    );
    assert!(
        before_anon
            .iter()
            .any(|s| s.contains("InnerMethodTypeParams(Anonymous(") && s.contains("member=0)")),
        "expected InnerMethodTypeParams(Anonymous) at member=0: {before_anon:#?}"
    );
    assert!(
        after_anon
            .iter()
            .any(|s| s.contains("InnerMethodTypeParams(Anonymous(") && s.contains("member=1)")),
        "expected InnerMethodTypeParams(Anonymous) at member=1: {after_anon:#?}"
    );
    let (before_anon_bound, after_anon_bound) = assert_java_edit(
        "anonymous class method bound changed",
        &anonymous("void pad() {}", "P"),
        &anonymous("void pad() {}", "Q"),
    );
    assert!(
        before_anon_bound.iter().any(|s| {
            s.contains("InnerMethodTypeParams(Anonymous(")
                && s.contains("inner_bounds=Some(")
                && s.contains("\"P\"")
        }),
        "expected anonymous class inner_bounds to contain P before edit: {before_anon_bound:#?}"
    );
    assert!(
        after_anon_bound.iter().any(|s| {
            s.contains("InnerMethodTypeParams(Anonymous(")
                && s.contains("inner_bounds=Some(")
                && s.contains("\"Q\"")
        }),
        "expected anonymous class inner_bounds to contain Q after edit: {after_anon_bound:#?}"
    );
}

/// An expression-bodied Kotlin function stores its inferred return type,
/// which holds the type parameter of the function itself.
#[test]
fn kotlin_generic_function_shifted_and_bound_changed() {
    let source = |pad: &str, bound: &str| {
        format!(
            "open class P {{ fun v() = 1 }}\n\
             open class Q\n\
             {pad}\n\
             fun <T : {bound}> use(t: T) = t.v()\n\
             fun <T : {bound}> id(t: T) = t\n\
             fun f(p: P) = id(p).v()\n"
        )
    };
    let (before_shift, after_shift) = assert_kotlin_edit(
        "kotlin function shifted by an insert",
        &source("", "P"),
        &source("fun pad() {}", "P"),
    );
    assert!(
        before_shift
            .iter()
            .any(|s| s.starts_with("inferred return ")
                && s.contains("MethodTypeParams")
                && s.contains("/ id #0")),
        "expected Kotlin fn_inferred_return_type to store TypeParam for id: {before_shift:#?}"
    );
    assert!(
        after_shift.iter().any(|s| s.starts_with("inferred return ")
            && s.contains("top_level=4")
            && s.contains("/ id #0")),
        "expected Kotlin id top_level to shift to 4: {after_shift:#?}"
    );
    assert_kotlin_edit(
        "kotlin function shifted by a removal",
        &source("fun pad() {}", "P"),
        &source("", "P"),
    );
    let (before_bound, after_bound) = assert_kotlin_edit(
        "kotlin function bound changed",
        &source("fun pad() {}", "P"),
        &source("fun pad() {}", "Q"),
    );
    assert!(
        before_bound.iter().any(|s| {
            s.starts_with("inferred return ") && s.contains("/ id #0") && s.contains("bounds=[P@")
        }),
        "expected Kotlin id return type bounded by P: {before_bound:#?}"
    );
    assert!(
        after_bound.iter().any(|s| {
            s.starts_with("inferred return ") && s.contains("/ id #0") && s.contains("bounds=[Q@")
        }),
        "expected Kotlin id return type bounded by Q: {after_bound:#?}"
    );
}
