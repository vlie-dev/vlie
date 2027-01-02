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

/// REQ-0734: sealed-sibling widening follows import aliases, type aliases,
/// and nested sealed supertypes, and handles Java sealed interfaces.
#[test]
fn widening_follows_sealed_siblings_through_aliases_and_nested_sealed() {
    // Type alias + import alias to a sealed interface.
    let files = [
        ("p/S.kt", "package p\nsealed interface S"),
        ("p/Alias.kt", "package p\ntypealias BaseS = S"),
        ("p/A.kt", "package p\nclass A : S"),
        (
            "p/Provider.kt",
            "package p\ninterface Provider { fun s(): S }",
        ),
        (
            "p/Use.kt",
            "package p\nfun f(p: Provider) = when (p.s()) { is A -> 1 }",
        ),
        OTHER,
    ];
    let (paths, reason) = search(
        &[(
            "q/C.kt",
            None,
            Some("package q\nimport p.BaseS as LocalS\nclass C : LocalS"),
        )],
        &files,
    );
    assert_eq!(reason, None);
    assert_eq!(paths, ["p/A.kt", "p/Use.kt"]);

    // Nested sealed supertype: adding a subtype of sealed M reaches siblings of S.
    let files = [
        ("p/S.kt", "package p\nsealed interface S"),
        ("p/M.kt", "package p\nsealed interface M : S"),
        ("p/B.kt", "package p\nclass B : S"),
        (
            "p/Provider.kt",
            "package p\ninterface Provider { fun s(): S }",
        ),
        (
            "p/Use.kt",
            "package p\nfun f(p: Provider) = when (p.s()) { is B -> 1 }",
        ),
        OTHER,
    ];
    let (paths, reason) = search(&[("p/C.kt", None, Some("package p\nclass C : M"))], &files);
    assert_eq!(reason, None);
    assert_eq!(paths, ["p/M.kt", "p/B.kt", "p/Use.kt"]);

    // Java sealed interface with subtypes in separate files.
    let files = [
        (
            "p/S.java",
            "package p; sealed interface S permits A, B, C {}",
        ),
        ("p/A.java", "package p; final class A implements S {}"),
        ("p/B.java", "package p; final class B implements S {}"),
        (
            "p/Provider.java",
            "package p; interface Provider { S s(); }",
        ),
        (
            "p/Use.java",
            "package p; class Use { \
             int f(Provider p) { return switch (p.s()) { case A a -> 1; case B b -> 2; }; } }",
        ),
        OTHER,
    ];
    let (paths, reason) = search(
        &[(
            "p/C.java",
            None,
            Some("package p; final class C implements S {}"),
        )],
        &files,
    );
    assert_eq!(reason, None);
    assert_eq!(paths, ["p/S.java", "p/A.java", "p/B.java", "p/Use.java"]);

    // Cyclic sealed hierarchy terminates.
    let files = [
        ("p/S1.kt", "package p\nsealed interface S1 : S2"),
        ("p/S2.kt", "package p\nsealed interface S2 : S1"),
        OTHER,
    ];
    let (paths, reason) = search(&[("p/C.kt", None, Some("package p\nclass C : S1"))], &files);
    assert_eq!(reason, None);
    assert_eq!(paths, ["p/S1.kt", "p/S2.kt"]);
}

/// REQ-0734: a type header change widens through chained type-parameter
/// bounds and enclosing non-static inner-class scopes, while respecting
/// static/non-inner boundaries, shadowing, and cyclic bounds.
#[test]
fn widening_follows_chained_bounds_and_outer_type_parameters() {
    let files = [
        (
            "p/Chained.java",
            "package p; class Chained<U extends Rows, T extends U> { \
             T chainedRows() { return null; } }",
        ),
        (
            "p/Cyclic.java",
            "package p; class Cyclic<A extends B, B extends A> { \
             A cyclicRows() { return null; } }",
        ),
        (
            "p/Outer.java",
            "package p; class Outer<T extends Rows> { \
             class Inner { T innerRows() { return null; } } \
             class Mid { class Deep { T deepRows() { return null; } } } \
             static class Nested { T staticRows() { return null; } } \
             class Shadow<T> { T shadowRows() { return null; } } \
             }",
        ),
        (
            "p/KtOuter.kt",
            "package p\nclass KtOuter<T : Rows> { \
             inner class Inner { fun ktInnerRows(): T = TODO() } \
             class Nested { fun ktNestedRows(): T = TODO() } \
             }",
        ),
        (
            "p/ChainedUser.java",
            "package p; class ChainedUser { \
             void f(Chained<?, ?> c) { X x = c.chainedRows(); } }",
        ),
        (
            "p/CyclicUser.java",
            "package p; class CyclicUser { \
             void f(Cyclic<?, ?> c) { Object o = c.cyclicRows(); } }",
        ),
        (
            "p/InnerUser.java",
            "package p; class InnerUser { \
             void f(Outer<?>.Inner i) { X x = i.innerRows(); } }",
        ),
        (
            "p/DeepUser.java",
            "package p; class DeepUser { \
             void f(Outer<?>.Mid.Deep d) { X x = d.deepRows(); } }",
        ),
        (
            "p/StaticUser.java",
            "package p; class StaticUser { \
             void f(Outer.Nested n) { Object o = n.staticRows(); } }",
        ),
        (
            "p/ShadowUser.java",
            "package p; class ShadowUser { \
             void f(Outer<?>.Shadow<?> s) { Object o = s.shadowRows(); } }",
        ),
        (
            "p/KtInnerUser.java",
            "package p; class KtInnerUser { \
             void f(KtOuter<?>.Inner i) { X x = i.ktInnerRows(); } }",
        ),
        (
            "p/KtNestedUser.java",
            "package p; class KtNestedUser { \
             void f(KtOuter.Nested n) { Object o = n.ktNestedRows(); } }",
        ),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/Rows.java",
            "package p; class Rows implements X {}",
            "package p; class Rows {}",
            &files,
        ),
        [
            "p/Chained.java",
            "p/Outer.java",
            "p/KtOuter.kt",
            "p/ChainedUser.java",
            "p/InnerUser.java",
            "p/DeepUser.java",
            "p/KtInnerUser.java",
        ]
    );
}

/// REQ-0734: a type header change widens through fields, generated getters,
/// Java records, Kotlin properties, bounded generic return types, transitive
/// subtypes, type aliases, and inferred Kotlin callers.
#[test]
fn widening_follows_member_declared_types_across_forms() {
    let files = [
        ("p/SubRows.java", "package p; class SubRows extends Rows {}"),
        ("p/Alias.kt", "package p\ntypealias AliasRows = Rows"),
        (
            "p/Members.java",
            "package p; class Members<T extends Rows> { \
             Rows field; \
             @Getter private Rows boxed; \
             SubRows subRows() { return null; } \
             T genericRows() { return null; } \
             int unrelated() { return 0; } \
             }",
        ),
        ("p/Rec.java", "package p; record Rec(Rows recRows) {}"),
        (
            "p/KtMembers.kt",
            "package p\n\
             class KtMembers { val ktRows: AliasRows = TODO() }\n\
             fun makeRows(): Rows = Rows()\n\
             val inferredRows = makeRows()",
        ),
        (
            "p/FieldUser.java",
            "package p; class FieldUser { void f(Members m) { X x = m.field; } }",
        ),
        (
            "p/GetterUser.java",
            "package p; class GetterUser { void f(Members m) { X x = m.getBoxed(); } }",
        ),
        (
            "p/SubUser.java",
            "package p; class SubUser { void f(Members m) { X x = m.subRows(); } }",
        ),
        (
            "p/GenericUser.java",
            "package p; class GenericUser { void f(Members m) { X x = m.genericRows(); } }",
        ),
        (
            "p/UnrelatedUser.java",
            "package p; class UnrelatedUser { void f(Members m) { int n = m.unrelated(); } }",
        ),
        (
            "p/RecUser.java",
            "package p; class RecUser { void f(Rec r) { X x = r.recRows(); } }",
        ),
        (
            "p/KtPropUser.java",
            "package p; class KtPropUser { void f(KtMembers k) { X x = k.getKtRows(); } }",
        ),
        ("p/InferredUser.kt", "package p\nfun read() = inferredRows"),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/Rows.java",
            "package p; class Rows implements X {}",
            "package p; class Rows {}",
            &files,
        ),
        [
            "p/SubRows.java",
            "p/Alias.kt",
            "p/Members.java",
            "p/Rec.java",
            "p/KtMembers.kt",
            "p/FieldUser.java",
            "p/GetterUser.java",
            "p/SubUser.java",
            "p/GenericUser.java",
            "p/RecUser.java",
            "p/KtPropUser.java",
            "p/InferredUser.kt",
        ]
    );
}

#[test]
fn widening_follows_outer_class_type_parameter_bounds_for_inner_sam_method() {
    // `Use.java` spells neither `Sam` nor `Outer`/`Inner`; only widening
    // through `Outer<T extends Sam>` -> `Inner.invoke` can reach it.
    let files = [
        (
            "p/Outer.java",
            "package p; class Outer<T extends Sam> { class Inner { void invoke(T fn) {} } }",
        ),
        (
            "p/Factory.java",
            "package p; class Factory { static Outer<Sam>.Inner make() { return null; } }",
        ),
        (
            "p/Use.java",
            "package p; class Use { void f() { Factory.make().invoke(() -> {}); } }",
        ),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/Sam.java",
            "package p; interface Sam { void run(); }",
            "package p; interface Sam { void run(); void extra(); }",
            &files,
        ),
        ["p/Outer.java", "p/Factory.java", "p/Use.java"]
    );
}

#[test]
fn widening_respects_shadowed_and_chained_enclosing_sam_bounds() {
    // `chained` declares its own `<T>`, shadowing `Outer`'s `T`, while `Inner`'s
    // `U extends T` still refers to `Outer`'s `T extends Sam`. `shadowed` uses
    // its own unbounded `<T>` and must not widen through `Outer`'s `T`.
    let files = [
        (
            "p/Outer.java",
            "package p; class Outer<T extends Sam> { class Inner<U extends T> { <T> void chained(U fn) {} <T> void shadowed(T fn) {} } }",
        ),
        (
            "p/Factory.java",
            "package p; class Factory { static Outer<Sam>.Inner<Sam> make() { return null; } }",
        ),
        (
            "p/ChainedUse.java",
            "package p; class ChainedUse { void f() { Factory.make().chained(() -> {}); } }",
        ),
        (
            "p/ShadowedUse.java",
            "package p; class ShadowedUse { void f() { Factory.make().shadowed(1); } }",
        ),
        OTHER,
    ];
    assert_eq!(
        edit(
            "p/Sam.java",
            "package p; interface Sam { void run(); }",
            "package p; interface Sam { void run(); void extra(); }",
            &files,
        ),
        ["p/Outer.java", "p/Factory.java", "p/ChainedUse.java"]
    );
}

#[test]
fn widening_walks_type_arguments_arrays_wildcards_and_function_components() {
    let files = [
        (
            "p/JavaMembers.java",
            "package p; class JavaMembers { Row[] arrayRows() { return null; } List<? super Row> wildcardRows() { return null; } Outer<Row>.Inner qualifiedRows() { return null; } List<?> plainRows() { return null; } }",
        ),
        (
            "p/KotlinMembers.kt",
            "package p\nfun arrayKt(): Array<Row> = TODO()\nfun parameterKt(): (Row) -> Unit = TODO()\nfun receiverKt(): Row.() -> Unit = TODO()\nfun resultKt(): () -> Row = TODO()\nfun contextKt(): context(Row) () -> Unit = TODO()\nfun unrelatedKt(): () -> Int = TODO()",
        ),
        (
            "p/ArrayReader.java",
            "package p; class ArrayReader { Object x(JavaMembers m) { return m.arrayRows(); } }",
        ),
        (
            "p/WildcardReader.java",
            "package p; class WildcardReader { Object x(JavaMembers m) { return m.wildcardRows(); } }",
        ),
        (
            "p/QualifiedReader.java",
            "package p; class QualifiedReader { Object x(JavaMembers m) { return m.qualifiedRows(); } }",
        ),
        (
            "p/PlainReader.java",
            "package p; class PlainReader { Object x(JavaMembers m) { return m.plainRows(); } }",
        ),
        ("p/ArrayReader.kt", "package p\nfun r1() = arrayKt()"),
        ("p/ParamReader.kt", "package p\nfun r2() = parameterKt()"),
        ("p/ReceiverReader.kt", "package p\nfun r3() = receiverKt()"),
        ("p/ResultReader.kt", "package p\nfun r4() = resultKt()"),
        ("p/ContextReader.kt", "package p\nfun r5() = contextKt()"),
        ("p/Unaffected.kt", "package p\nfun r6() = unrelatedKt()"),
    ];
    assert_eq!(
        edit(
            "p/Row.java",
            "package p; class Row implements Label {}",
            "package p; class Row {}",
            &files
        ),
        [
            "p/JavaMembers.java",
            "p/KotlinMembers.kt",
            "p/ArrayReader.java",
            "p/WildcardReader.java",
            "p/QualifiedReader.java",
            "p/ArrayReader.kt",
            "p/ParamReader.kt",
            "p/ReceiverReader.kt",
            "p/ResultReader.kt",
            "p/ContextReader.kt",
        ]
    );
}

#[test]
fn inferred_getters_widen_but_block_bodies_and_explicit_types_do_not() {
    let users = [
        (
            "p/Values.kt",
            "package p\nval inferred get() = changed()\nval explicit: Any get() = changed()\nfun block() { changed() }\nval unrelated = 0",
        ),
        ("p/Inferred.kt", "package p\nfun readInferred() = inferred"),
        ("p/Explicit.kt", "package p\nfun readExplicit() = explicit"),
        ("p/Block.kt", "package p\nfun readBlock() = block()"),
        ("p/Other.kt", "package p\nfun readOther() = unrelated"),
    ];
    let result = edit(
        "p/Producer.kt",
        "package p\nfun changed() = 0",
        "package p\nfun changed() = 0L",
        &users,
    );
    assert_eq!(result, ["p/Values.kt", "p/Inferred.kt"]);
}

#[test]
fn functional_interface_edits_widen_context_receivers_and_constructor_parameters() {
    let files = [
        (
            "p/Use.kt",
            "package p\ncontext(callback: Action) fun contextCall() = 0\nfun Action.extensionCall() = 0\nclass Primary(val callback: Action)\nclass Secondary { constructor(callback: Action) {} }\nfun unrelated() = 0",
        ),
        ("p/ContextUser.kt", "package p\nfun user1() = contextCall()"),
        (
            "p/ExtensionUser.kt",
            "package p\nfun user2(x: Any) = x.extensionCall()",
        ),
        ("p/PrimaryUser.kt", "package p\nfun user3() = Primary { 1 }"),
        (
            "p/SecondaryUser.java",
            "package p; class SecondaryUser { Object x = new Secondary(() -> 1); }",
        ),
        ("p/UnrelatedUser.kt", "package p\nfun user4() = unrelated()"),
    ];
    assert_eq!(
        edit(
            "p/Action.java",
            "package p; interface Action { int run(); }",
            "package p; interface Action { long run(); }",
            &files
        ),
        [
            "p/Use.kt",
            "p/ContextUser.kt",
            "p/ExtensionUser.kt",
            "p/PrimaryUser.kt",
            "p/SecondaryUser.java",
        ]
    );
}

#[test]
fn inferred_alias_chains_follow_renamed_static_imports_without_widening_explicit_types() {
    let files = [
        (
            "p/ProducerBridge.kt",
            "package p\nimport p.Producer.value as aliasedValue\nval inferred = aliasedValue()\nval explicit: Any = aliasedValue()",
        ),
        ("p/InferredReader.kt", "package p\nfun read1() = inferred"),
        ("p/ExplicitReader.kt", "package p\nfun read2() = explicit"),
        ("p/Unrelated.kt", "package p\nfun read3() = 1"),
    ];
    assert_eq!(
        edit(
            "p/Producer.java",
            "package p; class Producer { static int value() { return 1; } }",
            "package p; class Producer { static long value() { return 1; } }",
            &files
        ),
        ["p/ProducerBridge.kt", "p/InferredReader.kt"]
    );
}
