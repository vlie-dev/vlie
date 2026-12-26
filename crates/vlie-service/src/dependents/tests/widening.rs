// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regressions for the fixed point of dependent names (REQ-0734).

use super::*;

/// REQ-0734: transitive workspace subtypes, including across languages.
#[test]
fn widening_follows_subtypes() {
    let files = [
        (
            "p/Middle.java",
            "package p; abstract class Middle implements Contract {}",
        ),
        ("p/Leaf.kt", "package p\nclass Leaf : Middle()"),
        ("p/User.java", "package p; class User { Leaf leaf; }"),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/Contract.java",
            "package p; interface Contract {}",
            "package p; interface Contract { void run(); }",
            &files
        ),
        ["p/Middle.java", "p/Leaf.kt", "p/User.java"]
    );
}

/// REQ-0734: callers need not spell a lambda's target type, including
/// constructors and Kotlin functions projected under JVM names.
#[test]
fn widening_follows_functional_interface_parameters() {
    let files = [
        (
            "p/Registry.java",
            "package p; class Registry { static void register(Contract c) {} }",
        ),
        (
            "p/Listener.java",
            "package p; class Listener { Listener(Contract c) {} }",
        ),
        (
            "p/bridge.kt",
            "package p\n@JvmName(\"install\") fun attach(c: Contract) {}",
        ),
        (
            "p/Caller.java",
            "package p; class Caller { void go() { Registry.register(() -> {}); } }",
        ),
        (
            "p/Construct.java",
            "package p; class Construct { Object o = new Listener(() -> {}); }",
        ),
        (
            "p/Foreign.java",
            "package p; import static p.BridgeKt.install; \
             class Foreign { void go() { install(() -> {}); } }",
        ),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/Contract.java",
            "package p; interface Contract { void run(); }",
            "package p; interface Contract { void run(); void stop(); }",
            &files
        ),
        [
            "p/Registry.java",
            "p/Listener.java",
            "p/bridge.kt",
            "p/Caller.java",
            "p/Construct.java",
            "p/Foreign.java"
        ]
    );
}

/// REQ-0734: a Kotlin SAM reaches a Java method, a Kotlin inferred lambda
/// caller, and the Java name projected for a Kotlin method.
#[test]
fn widening_composes_parameter_and_inferred_routes() {
    let files = [
        (
            "p/Registry.java",
            "package p; class Registry { static int register(Callback c) { return 1; } }",
        ),
        (
            "p/Adapter.kt",
            "package p\nclass Adapter { @JvmName(\"bind\") fun attach(c: Callback) {} }",
        ),
        (
            "p/Caller.kt",
            "package p\nval result = Registry.register { 1 }",
        ),
        ("p/User.kt", "package p\nfun read() = result"),
        (
            "p/Member.java",
            "package p; class Member { void go(Provider p) { p.adapter().bind(() -> 1); } }",
        ),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/Callback.kt",
            "package p\nfun interface Callback { fun act(): Int }",
            "package p\nfun interface Callback { fun act(): String }",
            &files
        ),
        [
            "p/Registry.java",
            "p/Adapter.kt",
            "p/Caller.kt",
            "p/User.kt",
            "p/Member.java"
        ]
    );
}

/// REQ-0734: JVM setters take the property's type as a parameter, even
/// when the source has no method declaration to name the setter.
#[test]
fn widening_follows_projected_setter_parameters() {
    let files = [
        (
            "p/Registry.kt",
            "package p\nclass Registry { var callback: Contract = Contract {} }",
        ),
        (
            "p/Bridge.java",
            "package p; class Bridge { @Setter private Contract sink; }",
        ),
        (
            "p/Caller.java",
            "package p; class Caller { void go(Provider p) { \
             p.registry().setCallback(() -> {}); } }",
        ),
        (
            "p/Generated.java",
            "package p; class Generated { void go(Provider p) { p.bridge().setSink(() -> {}); } }",
        ),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/Contract.java",
            "package p; interface Contract { void run(); }",
            "package p; interface Contract { void run(int x); }",
            &files
        ),
        [
            "p/Registry.kt",
            "p/Bridge.java",
            "p/Caller.java",
            "p/Generated.java"
        ]
    );
}

/// REQ-0734: a JVM setter whose parameter is a class type variable takes
/// the functional interface named by its bound.
#[test]
fn widening_follows_generic_projected_setter_parameters() {
    let files = [
        (
            "p/Registry.kt",
            "package p\nclass Registry<T : Contract>(var callback: T)",
        ),
        (
            "p/Bridge.java",
            "package p; class Bridge<T extends Contract> { @Setter private T sink; }",
        ),
        (
            "p/Caller.java",
            "package p; class Caller { void go(Provider p) { \
             p.registry().setCallback(() -> {}); } }",
        ),
        (
            "p/Generated.java",
            "package p; class Generated { void go(Provider p) { \
             p.bridge().setSink(() -> {}); } }",
        ),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/Contract.java",
            "package p; interface Contract { void run(); }",
            "package p; interface Contract { void run(int x); }",
            &files,
        ),
        [
            "p/Registry.kt",
            "p/Bridge.java",
            "p/Caller.java",
            "p/Generated.java"
        ]
    );
}

/// REQ-0734: a deleted interface is still a seed, and a typealias and
/// import alias can carry its name to a Kotlin primary constructor.
#[test]
fn widening_follows_deleted_interfaces_through_aliases() {
    let files = [
        ("p/Alias.kt", "package p\ntypealias Callback = Contract"),
        (
            "q/Receiver.kt",
            "package q\nimport p.Callback as Action\nclass Receiver(action: Action)",
        ),
        ("q/User.kt", "package q\nfun call() { Receiver {} }"),
        OTHER,
    ];
    let (paths, reason) = search(
        &[(
            "p/Contract.java",
            Some("package p; interface Contract { void run(); }"),
            None,
        )],
        &files,
    );
    assert_eq!(reason, None);
    assert_eq!(paths, ["p/Alias.kt", "q/Receiver.kt", "q/User.kt"]);
}

/// REQ-0734: inferred types can propagate through more than one file;
/// the property getter is another spelling of its declaration.
#[test]
fn widening_follows_inferred_types() {
    let files = [
        ("p/Middle.kt", "package p\nval middle = source()"),
        ("p/Last.kt", "package p\nfun last() = middle"),
        (
            "p/Holder.kt",
            "package p\nclass Holder { val result = last() }",
        ),
        (
            "p/User.java",
            "package p; class User { Object use(Holder h) { return h.getResult(); } }",
        ),
        (
            "p/Explicit.kt",
            "package p\nval fixed: Any = source()\nval untouched = 0\nfun block() { source() }",
        ),
        (
            "p/Unaffected.kt",
            "package p\nfun readFixed() = fixed.toString() + untouched\n\
             fun callBlock() { block() }",
        ),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/Source.kt",
            "package p\nfun source() = 1",
            "package p\nfun source() = \"x\"",
            &files
        ),
        [
            "p/Middle.kt",
            "p/Last.kt",
            "p/Holder.kt",
            "p/User.java",
            "p/Explicit.kt"
        ]
    );
}

/// REQ-0734: an inferred delegated property calls the convention function
/// through `by`, even when the override has no `operator` modifier.
#[test]
fn widening_follows_delegated_inferred_types() {
    let files = [
        (
            "p/Parent.kt",
            "package p\nimport kotlin.reflect.KProperty\n\
             interface Parent<T> { operator fun getValue(r: Any?, p: KProperty<*>): T }",
        ),
        (
            "p/Factory.kt",
            "package p\nfun makeDelegate(): Delegate = Delegate()",
        ),
        (
            "p/Delegated.kt",
            "package p\nval selected by makeDelegate()\nval fixed: Any by makeDelegate()",
        ),
        ("p/User.kt", "package p\nfun read() = selected"),
        (
            "p/JavaUser.java",
            "package p; class JavaUser { Object read() { return DelegatedKt.getSelected(); } }",
        ),
        ("p/Unaffected.kt", "package p\nfun readFixed() = fixed"),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/Delegate.kt",
            "package p\nimport kotlin.reflect.KProperty\n\
             class Delegate : Parent<Any> { \
             override fun getValue(r: Any?, p: KProperty<*>): Int = 1 }",
            "package p\nimport kotlin.reflect.KProperty\n\
             class Delegate : Parent<Any> { \
             override fun getValue(r: Any?, p: KProperty<*>): String = \"x\" }",
            &files,
        ),
        [
            "p/Parent.kt",
            "p/Factory.kt",
            "p/Delegated.kt",
            "p/User.kt",
            "p/JavaUser.java"
        ]
    );
}

/// REQ-0734: incomplete hierarchies and mutually inferred types terminate.
#[test]
fn widening_terminates_on_cycles() {
    let files = [
        ("p/B.java", "package p; interface B extends A {}"),
        ("p/C.java", "package p; interface C extends B {}"),
        ("p/User.java", "package p; class User { C value; }"),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/A.java",
            "package p; interface A extends C {}",
            "package p; interface A extends C { void run(); }",
            &files
        ),
        ["p/B.java", "p/C.java", "p/User.java"]
    );
    let files = [
        ("p/First.kt", "package p\nval first = second + source()"),
        ("p/Second.kt", "package p\nval second = first"),
        ("p/User.kt", "package p\nfun read() = second"),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/Source.kt",
            "package p\nfun source() = 1",
            "package p\nfun source() = 1L",
            &files
        ),
        ["p/First.kt", "p/Second.kt", "p/User.kt"]
    );
}
