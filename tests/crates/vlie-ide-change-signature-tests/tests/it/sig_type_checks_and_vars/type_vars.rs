// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class and method type parameters, subclass type-variable substitution and
//! renaming, bounded type parameters, type-variable arrays, and out-of-scope
//! refusals across Java and Kotlin.

use super::{assert_changes, assert_refuses};

#[test]
fn class_type_parameter_identity_and_erasure() {
    // T converts to itself and to Object, not to another class type parameter or String.
    assert_changes(
        "Box.java",
        "class Box<T> {
    void f(Object x) {}
    void use(T t) { f(t); }
}",
        "f(Object",
        &[("parameters", "#0 T x")],
        &["void f(T x)"],
    );

    assert_changes(
        "Box.java",
        "class Box<T> {
    void f(T x) {}
    void use(T t) { f(t); }
}",
        "f(T",
        &[("parameters", "#0 Object x")],
        &["void f(Object x)"],
    );

    assert_refuses(
        "Box.java",
        "class Box<T> {
    void f(Object x) {}
    void use(Object o) { f(o); }
}",
        "f(Object",
        &[("parameters", "#0 T x")],
        "an argument at Box.java:3",
    );

    assert_refuses(
        "Box.java",
        "class Box<T> {
    void f(Object x) {}
    void use() { f(\"lit\"); }
}",
        "f(Object",
        &[("parameters", "#0 T x")],
        "an argument at Box.java:3",
    );

    // Distinct type parameters A and B on the same class do not convert to each other.
    assert_changes(
        "Pair.java",
        "class Pair<A, B> {
    void f(Object x) {}
    void use(A a) { f(a); }
}",
        "f(Object",
        &[("parameters", "#0 A x")],
        &["void f(A x)"],
    );

    assert_refuses(
        "Pair.java",
        "class Pair<A, B> {
    void f(Object x) {}
    void use(B b) { f(b); }
}",
        "f(Object",
        &[("parameters", "#0 A x")],
        "an argument at Pair.java:3",
    );

    assert_refuses(
        "Pair.java",
        "class Pair<A, B> {
    void f(A x) {}
    void use(A a) { f(a); }
}",
        "f(A",
        &[("parameters", "#0 B x")],
        "an argument at Pair.java:3",
    );
}

#[test]
fn method_type_parameter_identity_and_recursive_calls() {
    // Method type parameter U widens to Object while body and recursive call remain valid.
    assert_changes(
        "Util.java",
        "class Util {
    <U> void f(U x) {}
    <U> void caller(U u) { f(u); }
}",
        "f(U",
        &[("parameters", "#0 Object x")],
        &["<U> void f(Object x)"],
    );

    // Returning U widens to Object when body returns parameter U.
    assert_changes(
        "Util.java",
        "class Util {
    <U> U id(U x) { return x; }
    void use() { id(\"hi\"); }
}",
        "id(U",
        &[("return_type", "Object")],
        &["<U> Object id(U x)"],
    );

    // Recursive call passing U as second parameter fits when second parameter becomes U.
    assert_changes(
        "Util.java",
        "class Util {
    <U> void f(U a, Object b) { f(a, a); }
}",
        "f(U",
        &[("parameters", "#0 U a, #1 U b")],
        &["<U> void f(U a, U b)"],
    );

    // Recursive call passing U refuses when second parameter becomes distinct method param V.
    assert_refuses(
        "Util.java",
        "class Util {
    <U, V> void f(U a, Object b) { f(a, a); }
}",
        "f(U",
        &[("parameters", "#0 U a, #1 V b")],
        "an argument at Util.java:2",
    );

    // Method type parameter U does not convert to String.
    assert_refuses(
        "Util.java",
        "class Util {
    <U> void f(U a, Object b) { f(a, a); }
}",
        "f(U",
        &[("parameters", "#0 U a, #1 String b")],
        "an argument at Util.java:2",
    );

    // Returning Object refuses narrowing to method type parameter U.
    assert_refuses(
        "Util.java",
        "class Util {
    <U> Object f(U x) { return new Object(); }
}",
        "f(U",
        &[("return_type", "U")],
        "a `return` at Util.java:2",
    );
}

#[test]
fn out_of_scope_type_variables_are_refused() {
    // Non-generic class cannot name T in parameter or return type.
    assert_refuses(
        "Box.java",
        "class Box {
    void f(int a) {}
}",
        "f(int",
        &[("parameters", "#0 T a")],
        "does not resolve in scope",
    );

    assert_refuses(
        "Box.java",
        "class Box {
    int f() { return 1; }
}",
        "f()",
        &[("return_type", "U")],
        "does not resolve in scope",
    );

    // Type parameter of a sibling method is not in scope.
    assert_refuses(
        "Box.java",
        "class Box {
    <U> void other(U u) {}
    void f(Object a) {}
}",
        "f(Object",
        &[("parameters", "#0 U a")],
        "does not resolve in scope",
    );

    // Type parameter of a subclass is not in scope on the base class.
    assert_refuses(
        "Base.java",
        "class Base {
    void f(Object a) {}
}
class Sub<E> extends Base {
    @Override void f(Object a) {}
}",
        "f(Object",
        &[("parameters", "#0 E a")],
        "does not resolve in scope",
    );

    // Type parameter of an unrelated class in the same file is not in scope.
    assert_refuses(
        "Box.java",
        "class Other<V> {}
class Box {
    void f(Object a) {}
}",
        "f(Object",
        &[("parameters", "#0 V a")],
        "does not resolve in scope",
    );
}

#[test]
fn subclass_concrete_type_variable_substitution() {
    // Changing Base<T>.f(Object) -> Base<T>.f(T) substitutes String in StrBox.
    assert_changes(
        "Box.java",
        "class Box<T> {
    void f(Object x) {}
}
class StrBox extends Box<String> {
    @Override void f(Object x) { x.toString(); }
}",
        "f(Object",
        &[("parameters", "#0 T x")],
        &["void f(T x)", "void f(String x)"],
    );

    // Changing Box<T>.f(T) -> Box<T>.f(Object) updates StrBox.f(String) -> Object.
    assert_changes(
        "Box.java",
        "class Box<T> {
    void f(T x) {}
}
class StrBox extends Box<String> {
    @Override void f(String x) { x.hashCode(); }
}",
        "f(T",
        &[("parameters", "#0 Object x")],
        &["void f(Object x)", "@Override void f(Object x)"],
    );

    // Widening Box<T>.f(T) -> Object refuses if StrBox body relies on String.length().
    assert_refuses(
        "Box.java",
        "class Box<T> {
    int f(T x) { return 0; }
}
class StrBox extends Box<String> {
    @Override int f(String x) { return x.length(); }
}",
        "f(T",
        &[("parameters", "#0 Object x")],
        "a use of the parameter at Box.java:5",
    );

    // Changing return type Object -> T substitutes String in StrBox and validates its return.
    assert_changes(
        "Box.java",
        "class Box<T> {
    Object f(T x) { return x; }
}
class StrBox extends Box<String> {
    @Override Object f(String x) { return \"ok\"; }
}",
        "f(T",
        &[("return_type", "T")],
        &["T f(T x)", "@Override String f(String x)"],
    );

    // Changing return type Object -> T refuses when StrBox returns a non-String Object.
    assert_refuses(
        "Box.java",
        "class Box<T> {
    Object f(T x) { return x; }
}
class StrBox extends Box<String> {
    @Override Object f(String x) { return new Object(); }
}",
        "f(T",
        &[("return_type", "T")],
        "a `return` at Box.java:5",
    );

    // Interface implementation with concrete type argument.
    assert_changes(
        "Sink.java",
        "interface Sink<T> {
    void accept(Object x);
    void flush();
}
class IntSink implements Sink<Integer> {
    @Override public void accept(Object x) {}
    @Override public void flush() {}
}",
        "accept(Object",
        &[("parameters", "#0 T x")],
        &["void accept(T x);", "public void accept(Integer x)"],
    );
}

#[test]
fn subclass_renamed_and_reordered_type_parameters() {
    // Sub<E> extends Base<E>: T adapts to E.
    assert_changes(
        "Base.java",
        "class Base<T> {
    void f(Object x) {}
}
class Sub<E> extends Base<E> {
    @Override void f(Object x) {}
}",
        "f(Object",
        &[("parameters", "#0 T x")],
        &["void f(T x)", "@Override void f(E x)"],
    );

    // Swapped type parameter order: Sub<X, Y> extends Base<Y, X>.
    assert_changes(
        "Base.java",
        "class Base<A, B> {
    void f(Object a, Object b) {}
}
class Sub<X, Y> extends Base<Y, X> {
    @Override void f(Object a, Object b) {}
}",
        "f(Object",
        &[("parameters", "#0 A a, #1 B b")],
        &["void f(A a, B b)", "@Override void f(Y a, X b)"],
    );

    // Multi-level generic inheritance: Root<T> -> Mid<M> -> Leaf<L>.
    assert_changes(
        "Root.java",
        "class Root<T> {
    void f(Object x) {}
}
class Mid<M> extends Root<M> {
    @Override void f(Object x) {}
}
class Leaf<L> extends Mid<L> {
    @Override void f(Object x) {}
}",
        "f(Object",
        &[("parameters", "#0 T x")],
        &[
            "void f(T x)",
            "@Override void f(M x)",
            "@Override void f(L x)",
        ],
    );

    // Parameterized substitution: ListSub<E> extends Base<List<E>>.
    assert_changes(
        "Base.java",
        "import java.util.*;
class Base<T> {
    void f(Object x) {}
}
class ListSub<E> extends Base<List<E>> {
    @Override void f(Object x) {}
}",
        "f(Object",
        &[("parameters", "#0 T x")],
        &["void f(T x)", "@Override void f(List<E> x)"],
    );

    // Return type adaptation through renamed type parameter.
    assert_changes(
        "Base.java",
        "class Base<T> {
    Object f(T x) { return x; }
}
class Sub<E> extends Base<E> {
    @Override Object f(E x) { return x; }
}",
        "f(T",
        &[("return_type", "T")],
        &["T f(T x)", "@Override E f(E x)"],
    );
}

#[test]
fn bounded_type_parameters_single_multiple_and_recursive() {
    // <T extends Number>: T widens to Number and Object, refuses Integer.
    assert_changes(
        "NumBox.java",
        "class NumBox<T extends Number> {
    double f(T x) { return x.doubleValue(); }
    void use(T t) { f(t); }
}",
        "f(T",
        &[("parameters", "#0 Number x")],
        &["double f(Number x)"],
    );

    assert_changes(
        "NumBox.java",
        "class NumBox<T extends Number> {
    void f(T x) {}
    void use(T t) { f(t); }
}",
        "f(T",
        &[("parameters", "#0 Object x")],
        &["void f(Object x)"],
    );

    assert_refuses(
        "NumBox.java",
        "class NumBox<T extends Number> {
    double f(T x) { return x.doubleValue(); }
}",
        "f(T",
        &[("parameters", "#0 Object x")],
        "a use of the parameter at NumBox.java:2",
    );

    assert_refuses(
        "NumBox.java",
        "class NumBox<T extends Number> {
    void f(T x) {}
    void use(T t) { f(t); }
}",
        "f(T",
        &[("parameters", "#0 Integer x")],
        "an argument at NumBox.java:3",
    );

    // Narrowing from bound Number to T refuses when caller passes Number or Integer.
    assert_refuses(
        "NumBox.java",
        "class NumBox<T extends Number> {
    void f(Number x) {}
    void use(Number n) { f(n); }
}",
        "f(Number",
        &[("parameters", "#0 T x")],
        "an argument at NumBox.java:3",
    );

    assert_refuses(
        "NumBox.java",
        "class NumBox<T extends Number> {
    void f(Number x) {}
    void use(Integer i) { f(i); }
}",
        "f(Number",
        &[("parameters", "#0 T x")],
        "an argument at NumBox.java:3",
    );

    // Return type widening from bounded T to Number succeeds, to Integer refuses.
    assert_changes(
        "NumBox.java",
        "class NumBox<T extends Number> {
    T f(T x) { return x; }
}",
        "f(T",
        &[("return_type", "Number")],
        &["Number f(T x)"],
    );

    assert_refuses(
        "NumBox.java",
        "class NumBox<T extends Number> {
    T f(T x) { return x; }
}",
        "f(T",
        &[("return_type", "Integer")],
        "a `return` at NumBox.java:2",
    );

    // Multiple bounds: <T extends Number & Comparable<T>>.
    assert_changes(
        "Multi.java",
        "class Multi<T extends Number & Comparable<T>> {
    void f(T x) {}
    void use(T t) { f(t); }
}",
        "f(T",
        &[("parameters", "#0 Number x")],
        &["void f(Number x)"],
    );

    assert_changes(
        "Multi.java",
        "class Multi<T extends Number & Comparable<T>> {
    void f(T x) {}
    void use(T t) { f(t); }
}",
        "f(T",
        &[("parameters", "#0 Object x")],
        &["void f(Object x)"],
    );

    assert_refuses(
        "Multi.java",
        "class Multi<T extends Number & Comparable<T>> {
    void f(T x) {}
    void use(T t) { f(t); }
}",
        "f(T",
        &[("parameters", "#0 String x")],
        "an argument at Multi.java:3",
    );
}

#[test]
fn type_variable_arrays_covariance_and_refusals() {
    // T[] widens to Object[] and Object.
    assert_changes(
        "Box.java",
        "class Box<T> {
    void f(T[] a) {}
    void use(T[] arr) { f(arr); }
}",
        "f(T[]",
        &[("parameters", "#0 Object[] a")],
        &["void f(Object[] a)"],
    );

    assert_changes(
        "Box.java",
        "class Box<T> {
    void f(T[] a) {}
    void use(T[] arr) { f(arr); }
}",
        "f(T[]",
        &[("parameters", "#0 Object a")],
        &["void f(Object a)"],
    );

    // Object[] narrows to T[] when caller passes T[], refuses when caller passes Object[] or String[].
    assert_changes(
        "Box.java",
        "class Box<T> {
    void f(Object[] a) {}
    void use(T[] arr) { f(arr); }
}",
        "f(Object[]",
        &[("parameters", "#0 T[] a")],
        &["void f(T[] a)"],
    );

    assert_refuses(
        "Box.java",
        "class Box<T> {
    void f(Object[] a) {}
    void use(String[] arr) { f(arr); }
}",
        "f(Object[]",
        &[("parameters", "#0 T[] a")],
        "an argument at Box.java:3",
    );

    assert_refuses(
        "Box.java",
        "class Box<T> {
    void f(T[] a) {}
    void use(T[] arr) { f(arr); }
}",
        "f(T[]",
        &[("parameters", "#0 String[] a")],
        "an argument at Box.java:3",
    );

    // Bounded <T extends Number>: T[] widens to Number[], refuses Integer[].
    assert_changes(
        "NumBox.java",
        "class NumBox<T extends Number> {
    void f(T[] a) {}
    void use(T[] arr) { f(arr); }
}",
        "f(T[]",
        &[("parameters", "#0 Number[] a")],
        &["void f(Number[] a)"],
    );

    assert_refuses(
        "NumBox.java",
        "class NumBox<T extends Number> {
    void f(T[] a) {}
    void use(T[] arr) { f(arr); }
}",
        "f(T[]",
        &[("parameters", "#0 Integer[] a")],
        "an argument at NumBox.java:3",
    );
}

#[test]
fn kotlin_subclass_type_variable_adaptation_and_calls() {
    // Kotlin generic subclass with renamed type parameter adapts T -> E.
    assert_changes(
        "Base.java",
        "public class Base<T> {
    public void f(Object x) {}
}
// file: K.kt
class Sub<E> : Base<E>() {
    override fun f(x: Any?) {}
}",
        "f(Object",
        &[("parameters", "#0 T x")],
        &["public void f(T x)", "override fun f(x: E?)"],
    );

    // Kotlin concrete subclass adapts T -> String.
    assert_changes(
        "Base.java",
        "public class Base<T> {
    public void f(Object x) {}
}
// file: K.kt
class StrSub : Base<String>() {
    override fun f(x: Any?) {}
}",
        "f(Object",
        &[("parameters", "#0 T x")],
        &["public void f(T x)", "override fun f(x: String?)"],
    );

    // Kotlin subclass widening T -> Object.
    assert_changes(
        "Base.java",
        "public class Base<T> {
    public void f(T x) {}
}
// file: K.kt
class StrSub : Base<String>() {
    override fun f(x: String) {}
}",
        "f(T",
        &[("parameters", "#0 Object x")],
        &["public void f(Object x)", "override fun f(x: Any"],
    );

    // Kotlin caller passing T to Base<T>.f(T) succeeds when f widens to Object.
    assert_changes(
        "Base.java",
        "public class Base<T> {
    public void f(T x) {}
}
// file: K.kt
fun <X> use(b: Base<X>, x: X) {
    b.f(x)
}",
        "f(T",
        &[("parameters", "#0 Object x")],
        &["public void f(Object x)"],
    );
}
