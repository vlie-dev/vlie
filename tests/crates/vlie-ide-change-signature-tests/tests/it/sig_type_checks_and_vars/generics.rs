// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parameterized types, supertype parameterizations, wildcards (`? extends`,
//! `? super`, `?`), raw types, nested generics, and Kotlin variance (`in`/`out`)
//! and star projections (`*`).

use super::{assert_changes, assert_refuses};

#[test]
fn invariant_parameterized_types_and_supertypes() {
    for (old_ty, new_ty, fits) in [
        ("ArrayList<T>", "List<T>", true),
        ("ArrayList<T>", "Collection<T>", true),
        ("ArrayList<T>", "Iterable<T>", true),
        ("List<T>", "Collection<T>", true),
        ("List<T>", "Object", true),
        ("List<T>", "List<Object>", false),
        ("List<T>", "Collection<Object>", false),
        ("List<T>", "ArrayList<T>", false),
        ("List<String>", "Collection<String>", true),
        ("List<String>", "List<Object>", false),
        ("List<String>", "List<CharSequence>", false),
        ("List<Object>", "List<T>", false),
    ] {
        let source = format!(
            "import java.util.*;
class Box<T> {{
    void f({old_ty} a) {{}}
    void use({old_ty} v) {{ f(v); }}
}}"
        );
        let params = format!("#0 {new_ty} a");
        if fits {
            let written_ty = new_ty.replace("? extends Object", "?");
            assert_changes(
                "Box.java",
                &source,
                "f(",
                &[("parameters", &params)],
                &[&format!("void f({written_ty} a)")],
            );
        } else {
            assert_refuses(
                "Box.java",
                &source,
                "f(",
                &[("parameters", &params)],
                "an argument at Box.java:4",
            );
        }
    }
}

#[test]
fn multi_argument_generic_and_swapped_supertype_parameters() {
    // HashMap<K, V> widens to Map<K, V>, refuses Map<V, K> and Map<K, Object>.
    assert_changes(
        "Repo.java",
        "import java.util.*;
class Repo<K, V> {
    void f(HashMap<K, V> m) {}
    void use(HashMap<K, V> m) { f(m); }
}",
        "f(HashMap",
        &[("parameters", "#0 Map<K, V> m")],
        &["void f(Map<K, V> m)"],
    );

    for bad_ty in ["Map<V, K>", "Map<K, Object>", "Map<Object, V>"] {
        let source = "import java.util.*;
class Repo<K, V> {
    void f(HashMap<K, V> m) {}
    void use(HashMap<K, V> m) { f(m); }
}";
        let params = format!("#0 {bad_ty} m");
        assert_refuses(
            "Repo.java",
            source,
            "f(HashMap",
            &[("parameters", &params)],
            "an argument at Repo.java:4",
        );
    }

    // Custom supertype with swapped type arguments: SwapPipe<A, B> implements Pipe<B, A>.
    assert_changes(
        "Pipe.java",
        "interface Pipe<X, Y> {}
class SwapPipe<A, B> implements Pipe<B, A> {}
class Use<K, V> {
    void f(SwapPipe<K, V> p) {}
    void use(SwapPipe<K, V> p) { f(p); }
}",
        "f(SwapPipe",
        &[("parameters", "#0 Pipe<V, K> p")],
        &["void f(Pipe<V, K> p)"],
    );

    assert_refuses(
        "Pipe.java",
        "interface Pipe<X, Y> {}
class SwapPipe<A, B> implements Pipe<B, A> {}
class Use<K, V> {
    void f(SwapPipe<K, V> p) {}
    void use(SwapPipe<K, V> p) { f(p); }
}",
        "f(SwapPipe",
        &[("parameters", "#0 Pipe<K, V> p")],
        "an argument at Pipe.java:5",
    );
}

#[test]
fn covariant_extends_wildcards() {
    for (old_ty, new_ty, fits) in [
        ("List<T>", "List<? extends T>", true),
        ("List<T>", "Collection<? extends T>", true),
        ("List<T>", "List<? extends Object>", true),
        ("List<T>", "Collection<? extends Object>", true),
        ("ArrayList<T>", "Collection<? extends T>", true),
        ("List<? extends T>", "Collection<? extends T>", true),
        ("List<? extends T>", "Collection<? extends Object>", true),
        ("List<? extends T>", "List<T>", false),
        ("List<T>", "List<? extends String>", false),
        ("List<? extends Object>", "List<? extends T>", false),
        ("List<String>", "List<? extends CharSequence>", true),
        ("List<CharSequence>", "List<? extends String>", false),
    ] {
        let source = format!(
            "import java.util.*;
class Box<T> {{
    void f({old_ty} a) {{}}
    void use({old_ty} v) {{ f(v); }}
}}"
        );
        let params = format!("#0 {new_ty} a");
        if fits {
            let written_ty = new_ty.replace("? extends Object", "?");
            assert_changes(
                "Box.java",
                &source,
                "f(",
                &[("parameters", &params)],
                &[&format!("void f({written_ty} a)")],
            );
        } else {
            assert_refuses(
                "Box.java",
                &source,
                "f(",
                &[("parameters", &params)],
                "an argument at Box.java:4",
            );
        }
    }

    // Bounded type parameter with covariant wildcards.
    for (old_ty, new_ty, fits) in [
        ("List<T>", "List<? extends Number>", true),
        ("List<? extends T>", "Collection<? extends Number>", true),
        ("List<T>", "List<? extends Integer>", false),
    ] {
        let source = format!(
            "import java.util.*;
class NumBox<T extends Number> {{
    void f({old_ty} a) {{}}
    void use({old_ty} v) {{ f(v); }}
}}"
        );
        let params = format!("#0 {new_ty} a");
        if fits {
            assert_changes(
                "NumBox.java",
                &source,
                "f(",
                &[("parameters", &params)],
                &[&format!("void f({new_ty} a)")],
            );
        } else {
            assert_refuses(
                "NumBox.java",
                &source,
                "f(",
                &[("parameters", &params)],
                "an argument at NumBox.java:4",
            );
        }
    }
}

#[test]
fn contravariant_super_wildcards() {
    for (old_ty, new_ty, fits) in [
        ("List<Object>", "List<? super T>", true),
        ("List<Object>", "Collection<? super T>", true),
        ("List<T>", "List<? super T>", true),
        ("List<? super Object>", "List<? super T>", true),
        ("List<? super T>", "Collection<? super T>", true),
        ("List<? super T>", "List<? super Object>", false),
        ("List<? super T>", "List<T>", false),
        ("List<? super T>", "List<? extends T>", false),
        ("List<? extends T>", "List<? super T>", false),
        ("List<CharSequence>", "List<? super String>", true),
        ("List<String>", "List<? super CharSequence>", false),
    ] {
        let source = format!(
            "import java.util.*;
class Box<T> {{
    void f({old_ty} a) {{}}
    void use({old_ty} v) {{ f(v); }}
}}"
        );
        let params = format!("#0 {new_ty} a");
        if fits {
            let written_ty = new_ty.replace("? extends Object", "?");
            assert_changes(
                "Box.java",
                &source,
                "f(",
                &[("parameters", &params)],
                &[&format!("void f({written_ty} a)")],
            );
        } else {
            assert_refuses(
                "Box.java",
                &source,
                "f(",
                &[("parameters", &params)],
                "an argument at Box.java:4",
            );
        }
    }

    // Bounded <T extends Number>: List<Number> converts to List<? super T>, List<Integer> does not.
    assert_changes(
        "NumBox.java",
        "import java.util.*;
class NumBox<T extends Number> {
    void f(List<Number> a) {}
    void use(List<Number> v) { f(v); }
}",
        "f(List",
        &[("parameters", "#0 List<? super T> a")],
        &["void f(List<? super T> a)"],
    );

    assert_refuses(
        "NumBox.java",
        "import java.util.*;
class NumBox<T extends Number> {
    void f(List<Integer> a) {}
    void use(List<Integer> v) { f(v); }
}",
        "f(List",
        &[("parameters", "#0 List<? super T> a")],
        "an argument at NumBox.java:4",
    );
}

#[test]
fn unbounded_wildcards_and_partial_wildcards() {
    for (old_ty, new_ty, fits) in [
        ("List<T>", "List<?>", true),
        ("List<T>", "Collection<?>", true),
        ("List<? extends T>", "List<?>", true),
        ("List<? super T>", "List<?>", true),
        ("List<?>", "Collection<?>", true),
        ("List<?>", "Object", true),
        ("List<?>", "List<T>", false),
        ("List<?>", "List<? extends T>", false),
        ("List<?>", "List<? super T>", false),
        ("List<?>", "List<Object>", false),
    ] {
        let source = format!(
            "import java.util.*;
class Box<T> {{
    void f({old_ty} a) {{}}
    void use({old_ty} v) {{ f(v); }}
}}"
        );
        let params = format!("#0 {new_ty} a");
        if fits {
            let written_ty = new_ty.replace("? extends Object", "?");
            assert_changes(
                "Box.java",
                &source,
                "f(",
                &[("parameters", &params)],
                &[&format!("void f({written_ty} a)")],
            );
        } else {
            assert_refuses(
                "Box.java",
                &source,
                "f(",
                &[("parameters", &params)],
                "an argument at Box.java:4",
            );
        }
    }

    // Partial wildcards on two-argument generics.
    for (old_ty, new_ty, fits) in [
        ("Map<K, V>", "Map<?, ?>", true),
        ("Map<K, V>", "Map<K, ?>", true),
        ("Map<K, V>", "Map<?, V>", true),
        ("Map<?, ?>", "Map<K, V>", false),
        ("Map<K, ?>", "Map<K, V>", false),
    ] {
        let source = format!(
            "import java.util.*;
class Repo<K, V> {{
    void f({old_ty} m) {{}}
    void use({old_ty} m) {{ f(m); }}
}}"
        );
        let params = format!("#0 {new_ty} m");
        if fits {
            assert_changes(
                "Repo.java",
                &source,
                "f(",
                &[("parameters", &params)],
                &[&format!("void f({new_ty} m)")],
            );
        } else {
            assert_refuses(
                "Repo.java",
                &source,
                "f(",
                &[("parameters", &params)],
                "an argument at Repo.java:4",
            );
        }
    }
}

#[test]
fn raw_types_and_nested_generic_parameterizations() {
    // Raw type converts to parameterized type (JLS 5.1.9) and vice versa.
    assert_changes(
        "Box.java",
        "import java.util.*;
class Box<T> {
    void f(List a) {}
    void use(List raw) { f(raw); }
}",
        "f(List",
        &[("parameters", "#0 List<T> a")],
        &["void f(List<T> a)"],
    );

    assert_changes(
        "Box.java",
        "import java.util.*;
class Box<T> {
    void f(List<T> a) {}
    void use(List<T> typed) { f(typed); }
}",
        "f(List",
        &[("parameters", "#0 List a")],
        &["void f(List a)"],
    );

    // Nested generics: invariance in inner argument vs covariant wildcards.
    for (old_ty, new_ty, fits) in [
        ("List<List<T>>", "Collection<List<T>>", true),
        (
            "List<List<T>>",
            "List<? extends Collection<? extends T>>",
            true,
        ),
        ("List<List<T>>", "List<? extends Collection<T>>", true),
        ("List<List<T>>", "List<Collection<T>>", false),
        ("List<List<T>>", "List<? extends List<String>>", false),
        ("List<List<T>>", "List<? extends List<Object>>", false),
        ("List<List<T>>", "List<?>", true),
    ] {
        let source = format!(
            "import java.util.*;
class Box<T> {{
    void f({old_ty} a) {{}}
    void use({old_ty} v) {{ f(v); }}
}}"
        );
        let params = format!("#0 {new_ty} a");
        if fits {
            let written_ty = new_ty.replace("? extends Object", "?");
            assert_changes(
                "Box.java",
                &source,
                "f(",
                &[("parameters", &params)],
                &[&format!("void f({written_ty} a)")],
            );
        } else {
            assert_refuses(
                "Box.java",
                &source,
                "f(",
                &[("parameters", &params)],
                "an argument at Box.java:4",
            );
        }
    }
}

#[test]
fn generic_return_types_and_body_parameter_uses() {
    // Widening generic return type with no non-statement caller succeeds.
    assert_changes(
        "Box.java",
        "import java.util.*;
class Box<T> {
    ArrayList<T> f(ArrayList<T> l) { return l; }
    void use(ArrayList<T> l) { f(l); }
}",
        "f(ArrayList",
        &[("return_type", "List<T>")],
        &["List<T> f(ArrayList<T> l)"],
    );

    assert_changes(
        "Box.java",
        "import java.util.*;
class Box<T> {
    List<T> f(List<T> l) { return l; }
    void use(List<T> l) { f(l); }
}",
        "f(List",
        &[("return_type", "Collection<? extends T>")],
        &["Collection<? extends T> f(List<T> l)"],
    );

    // Narrowing generic return type refuses when body returns supertype.
    assert_refuses(
        "Box.java",
        "import java.util.*;
class Box<T> {
    List<T> f(List<T> l) { return l; }
}",
        "f(List",
        &[("return_type", "ArrayList<T>")],
        "a `return` at Box.java:3",
    );

    // Changing return type to one containing a type variable refuses non-statement callers.
    assert_refuses(
        "Box.java",
        "import java.util.*;
class Box<T> {
    ArrayList<T> f(ArrayList<T> l) { return l; }
    void use(ArrayList<T> l) { Collection<T> c = f(l); }
}",
        "f(ArrayList",
        &[("return_type", "List<T>")],
        "a use of the result at Box.java:4",
    );

    // Body uses of generic parameter: size() works on Collection<T>, get(0) refuses.
    assert_changes(
        "Box.java",
        "import java.util.*;
class Box<T> {
    int f(List<T> l) { return l.size(); }
}",
        "f(List",
        &[("parameters", "#0 Collection<T> l")],
        &["int f(Collection<T> l)"],
    );

    assert_refuses(
        "Box.java",
        "import java.util.*;
class Box<T> {
    T f(List<T> l) { return l.get(0); }
}",
        "f(List",
        &[("parameters", "#0 Collection<T> l")],
        "a use of the parameter at Box.java:3",
    );
}

#[test]
fn kotlin_variance_in_out_and_star_projections() {
    // Kotlin MutableList<String> fits Collection<? extends CharSequence>, List<? super String>, List<?>.
    for new_ty in [
        "Collection<? extends CharSequence>",
        "List<? super String>",
        "List<?>",
        "Collection<?>",
    ] {
        let source = "import java.util.*;
public class B { public void f(List<String> a) {} }
// file: K.kt
fun k(b: B, xs: MutableList<String>) { b.f(xs) }";
        let params = format!("#0 {new_ty} a");
        assert_changes(
            "B.java",
            source,
            "f(List",
            &[("parameters", &params)],
            &[&format!("public void f({new_ty} a)")],
        );
    }

    // Kotlin read-only List<String> (covariant `out`) widens to Collection<? extends CharSequence> and Collection<?>.
    assert_changes(
        "B.java",
        "import java.util.*;
public class B { public void f(List<String> a) {} }
// file: K.kt
fun k(b: B, xs: List<String>) { b.f(xs) }",
        "f(List",
        &[("parameters", "#0 Collection<? extends CharSequence> a")],
        &["public void f(Collection<? extends CharSequence> a)"],
    );

    // Kotlin star-projected List<*> fits List<?> and Collection<?>, refuses List<String> and List<Object>.
    assert_changes(
        "B.java",
        "import java.util.*;
public class B { public void f(List<?> a) {} }
// file: K.kt
fun k(b: B, xs: List<*>) { b.f(xs) }",
        "f(List",
        &[("parameters", "#0 Collection<?> a")],
        &["public void f(Collection<?> a)"],
    );

    for bad_ty in ["List<String>", "List<Object>"] {
        let source = "import java.util.*;
public class B { public void f(List<?> a) {} }
// file: K.kt
fun k(b: B, xs: List<*>) { b.f(xs) }";
        let params = format!("#0 {bad_ty} a");
        assert_refuses(
            "B.java",
            source,
            "f(List",
            &[("parameters", &params)],
            "K.kt:1",
        );
    }

    // Kotlin use-site `out` and `in` projections passed to Java wildcards.
    assert_changes(
        "B.java",
        "import java.util.*;
public class B { public void f(List<? extends String> a) {} }
// file: K.kt
fun k(b: B, xs: MutableList<out String>) { b.f(xs) }",
        "f(List",
        &[("parameters", "#0 Collection<? extends CharSequence> a")],
        &["public void f(Collection<? extends CharSequence> a)"],
    );

    assert_refuses(
        "B.java",
        "import java.util.*;
public class B { public void f(List<? extends CharSequence> a) {} }
// file: K.kt
fun k(b: B, xs: MutableList<out CharSequence>) { b.f(xs) }",
        "f(List",
        &[("parameters", "#0 List<? extends String> a")],
        "an argument at K.kt:1",
    );

    assert_changes(
        "B.java",
        "import java.util.*;
public class B { public void f(List<? super CharSequence> a) {} }
// file: K.kt
fun k(b: B, xs: MutableList<in CharSequence>) { b.f(xs) }",
        "f(List",
        &[("parameters", "#0 List<? super String> a")],
        &["public void f(List<? super String> a)"],
    );

    assert_refuses(
        "B.java",
        "import java.util.*;
public class B { public void f(List<? super String> a) {} }
// file: K.kt
fun k(b: B, xs: MutableList<in String>) { b.f(xs) }",
        "f(List",
        &[("parameters", "#0 List<? super CharSequence> a")],
        "an argument at K.kt:1",
    );

    // Kotlin caller with star-projected Java target.
    assert_changes(
        "Box.java",
        "import java.util.*;
public class Box<T> { public void f(List<T> a) {} }
// file: K.kt
fun k(b: Box<String>, xs: MutableList<String>) { b.f(xs) }",
        "f(List",
        &[("parameters", "#0 Collection<?> a")],
        &["public void f(Collection<?> a)"],
    );
}
