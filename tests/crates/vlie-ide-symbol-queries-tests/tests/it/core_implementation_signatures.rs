// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which methods of generic supertypes a method overrides (JLS 8.4.2, 4.8).

use vlie_test_mocks::TestDb;

use rowan::TextSize;
use rustc_hash::FxHashSet;
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_ide_symbol_queries::implementation::{implementation, joined_through_subtypes};
use vlie_ide_symbol_queries::navigation::{symbol_at, symbol_view};
use vlie_salsa::SourceFile;

/// The classes of `java.lang` that the tests name.
const LANG: &[&str] = &[
    "public class Object {}",
    "public class String {}",
    "public class Number {}",
    "public class Integer extends Number {}",
    "public interface Comparable<T> {}",
];

/// A database with [`LANG`] and the files `sources`, and those files.
fn workspace(sources: &[(&str, Language)]) -> (TestDb, Vec<SourceFile>) {
    let mut db = TestDb::new();
    for (index, class) in LANG.iter().enumerate() {
        let text = format!("package java.lang;\n{class}\n");
        db.add_file_at(&format!("lang/L{index}.java"), &text, Language::Java);
    }
    let files = sources
        .iter()
        .map(|(text, language)| db.add_file_lang(text, *language).0)
        .collect();
    db.seal_workspace();
    (db, files)
}

fn at(text: &str, nth: usize) -> TextSize {
    let (offset, _) = text.match_indices("put").nth(nth).unwrap();
    TextSize::try_from(offset).unwrap()
}

/// Which of the names `put` in the last of `sources` name an implementation
/// of the first `put` of the first one, counted from 0 in that file.
fn implementing(sources: &[(&str, Language)]) -> Vec<usize> {
    let (db, files) = workspace(sources);
    let (&(first, _), &(last, _)) = (sources.first().unwrap(), sources.last().unwrap());
    let declaring = files.last().unwrap().file_id(db.db());
    let found = implementation(db.db(), files[0], at(first, 0));
    let count = last.matches("put").count();
    (0..count)
        .filter(|&nth| {
            let offset = at(last, nth);
            found
                .iter()
                .any(|t| t.file == declaring && t.focus_range.start() == offset)
        })
        .collect()
}

fn java(text: &str) -> Vec<usize> {
    implementing(&[(text, Language::Java)])
}

fn kotlin(text: &str) -> Vec<usize> {
    implementing(&[(text, Language::Kotlin)])
}

/// JLS 4.8, 8.4.2: a class that extends a raw type inherits each method with
/// its erasure, also through a class that gives an argument, and a method that
/// takes another type is an overload.
#[test]
fn a_raw_supertype_gives_the_erasure_of_the_parameter() {
    for (text, expected) in [
        (
            "class A<T extends Number> { void put(T x) {} } class B extends A { \
             void put(String x) {} void put(Number x) {} void put(Object x) {} }",
            &[2][..],
        ),
        (
            "class A<T> { void put(T x) {} } class B extends A { \
             void put(String x) {} void put(Object x) {} }",
            &[2],
        ),
        (
            "class A<T extends Number> { void put(T[] x) {} } class B extends A { \
             void put(String[] x) {} void put(Number[] x) {} void put(Number x) {} }",
            &[2],
        ),
        (
            "class A<T> { void put(T x) {} } class M<T> extends A<String> {} \
             class B extends M { void put(String x) {} void put(Object x) {} }",
            &[2],
        ),
        // A method of a raw type has no type variables of its own either.
        (
            "class A<S> { <T> void put(T x) {} } \
             class B extends A { <T> void put(T x) {} } class C extends A { void put(Object x) {} }",
            &[2],
        ),
    ] {
        assert_eq!(java(text), expected, "{text}");
    }
}

/// JLS 4.6, 8.4.2: a type variable given to the supertype is overridden by
/// the same variable or by its erasure, its leftmost bound, and by no other
/// variable or class.
#[test]
fn a_type_variable_argument_is_compared_by_its_identity_and_its_bound() {
    for (text, expected) in [
        (
            "class A<T> { void put(T x) {} } class B<U extends Number> extends A<U> { \
             void put(String x) {} void put(U x) {} void put(Object x) {} }",
            &[2][..],
        ),
        (
            "class A<T> { void put(T x) {} } \
             class B<U extends Number> extends A<U> { void put(Number x) {} }",
            &[1],
        ),
        (
            "class A<T> { void put(T x) {} } \
             class B<U extends Number, V extends U> extends A<V> { void put(Number x) {} }",
            &[1],
        ),
        (
            "class A<T> { void put(T x) {} } \
             class B<U extends Number & Comparable<U>> extends A<U> { \
             void put(Comparable<U> x) {} void put(Number x) {} }",
            &[2],
        ),
        (
            "class A<T> { void put(T x) {} } class B<U, V> extends A<U> { void put(V x) {} }",
            &[],
        ),
        (
            "class A<S extends Number, T> { void put(S x, T y) {} } \
             class B<X, Y extends Number> extends A<Y, X> { \
             void put(X x, Y y) {} void put(Y x, X y) {} }",
            &[2],
        ),
        // The class `T` isn't the type variable of the same name.
        (
            "class T {} class A<T extends Number> { void put(T x) {} } \
             class B extends A<Integer> { void put(T x) {} void put(Integer x) {} }",
            &[2],
        ),
    ] {
        assert_eq!(java(text), expected, "{text}");
    }
}

/// JLS 8.4.2: the type variables of a method compare by position, or all of
/// them are erased. A bound that is a variable of the class takes the
/// argument of that one.
#[test]
fn the_type_variables_of_a_method_match_by_position_or_erasure() {
    for (text, expected) in [
        (
            "class A<T> { <U extends T> void put(U x) {} } \
             class B extends A<Number> { void put(Number x) {} void put(String x) {} } \
             class C extends A<Number> { <V extends Number> void put(V x) {} }",
            &[1, 3][..],
        ),
        (
            "class A<S> { <T> void put(T x, S y) {} } \
             class B<S> extends A<S> { void put(Object x, S y) {} } \
             class C<S> extends A<S> { void put(Object x, Object y) {} } \
             class D<S> extends A<S> { <U> void put(U x, S y) {} }",
            &[2, 3],
        ),
        (
            "class A { void put(String x) {} } class B extends A { <T> void put(String x) {} }",
            &[],
        ),
        (
            "class A { void put(Object x) {} } class B<T> extends A { void put(T x) {} }",
            &[],
        ),
        (
            "class A { <S, T> void put(S x, T y) {} } \
             class B extends A { <T, S> void put(S x, T y) {} } \
             class C extends A { <X, Y> void put(X x, Y y) {} }",
            &[2],
        ),
    ] {
        assert_eq!(java(text), expected, "{text}");
    }
}

/// JLS 4.5, 4.8: a method of an inner class takes the type arguments of the
/// class around it from the type its subclass extends.
#[test]
fn an_inner_class_takes_the_arguments_of_the_class_around_it() {
    for (text, expected) in [
        (
            "class O<T extends Number> { class I { void put(T x) {} } \
             class J extends I { void put(T x) {} } class K extends I { void put(Number x) {} } \
             class L extends I { void put(String x) {} } }",
            &[1, 2][..],
        ),
        (
            "class O<T> { class I { void put(T x) {} } } \
             class J extends O<String>.I { J(O<String> o) { o.super(); } \
             void put(String x) {} void put(Number x) {} }",
            &[1],
        ),
        (
            "class O<T extends Number> { class I { void put(T x) {} } } \
             class J extends O.I { J(O o) { o.super(); } \
             void put(String x) {} void put(Number x) {} }",
            &[2],
        ),
    ] {
        assert_eq!(java(text), expected, "{text}");
    }
}

/// A class in a body sees the type variables of the method around it.
#[test]
fn a_body_class_compares_the_type_variables_of_the_method_around_it() {
    for (text, expected) in [
        (
            "interface C<T> { void put(T x); } class A { <U extends Number, V> void g() { \
             new C<U>() { public void put(U x) {} }; new C<U>() { public void put(Number x) {} }; \
             new C<U>() { public void put(String x) {} public void put(V x) {} }; } }",
            &[1, 2][..],
        ),
        (
            "interface C<T> { void put(T x); } class A { <U extends Number> void g() { \
             class L<V> implements C<U> { public void put(V x) {} public void put(U x) {} } \
             class M implements C { public void put(U x) {} public void put(Object x) {} } } }",
            &[2, 4],
        ),
    ] {
        assert_eq!(java(text), expected, "{text}");
    }
}

/// Kotlin takes no erasure for an override: the parameter has the type the
/// supertype gives it, and the receiver of an extension stays one.
#[test]
fn a_kotlin_function_overrides_by_the_type_the_supertype_gives() {
    for (text, expected) in [
        (
            "open class A<T> { open fun put(x: T) {} }\n\
             open class B<U : Number> : A<U>() {\n fun put(x: Number) {}\n \
             fun put(x: String) {}\n override fun put(x: U) {}\n}",
            &[3][..],
        ),
        (
            "open class A { open fun <T> put(x: T) {} }\n\
             class B : A() { fun put(x: Any?) {} }\n\
             class C : A() { override fun <S> put(x: S) {} }",
            &[2],
        ),
        (
            "interface A<T> { fun T.put() }\n\
             class B : A<String> { override fun String.put() {}\n fun Int.put() {}\n \
             fun put(x: String) {} }",
            &[1],
        ),
        (
            "open class A<T> { open fun put(x: T) {} }\n\
             class B : A<Int>() { fun put(x: Int?) {}\n override fun put(x: Int) {} }",
            &[2],
        ),
        (
            "open class O<T> { open inner class I { open fun put(x: T) {} }\n\
             inner class J : I() { override fun put(x: T) {}\n fun put(x: Int) {} } }\n",
            &[1],
        ),
        (
            "interface A<T> { val T.put: Int }\n\
             class B : A<String> { override val String.put get() = 1\n val Int.put get() = 1 }",
            &[1],
        ),
        (
            "interface A<T> { val List<T>.put: Int }\n\
             class B : A<String> { override val List<String>.put get() = 1 }\n\
             class C : A<String> { val List<Int>.put get() = 1 }",
            &[1],
        ),
    ] {
        assert_eq!(kotlin(text), expected, "{text}");
    }
}

/// Kotlin reads the types of a Java supertype, raw ones by their erasure and
/// a type variable that stands for `Int` as one that may be null, and Java
/// those of a Kotlin one, whose accessors take the argument too.
#[test]
fn an_override_across_languages_compares_the_types_the_supertype_gives() {
    let (java, kotlin) = (Language::Java, Language::Kotlin);
    for (sources, expected) in [
        (
            &[
                (
                    "public class J<T extends Number> { public void put(T x) {} }",
                    java,
                ),
                ("public class R extends J {}", java),
                (
                    "class B : R() { override fun put(x: Number?) {}\n fun put(x: String?) {} }",
                    kotlin,
                ),
            ][..],
            &[0][..],
        ),
        (
            &[
                ("public class J<T> { public void put(T x) {} }", java),
                (
                    "class B : J<Int>() { override fun put(x: Int) {} }\n\
                     class C : J<Int>() { override fun put(x: Int?) {} }\n\
                     class D : J<Int>() { fun put(x: Long) {} }",
                    kotlin,
                ),
            ],
            &[0, 1],
        ),
        (
            &[
                (
                    "interface A<T> { fun put(x: T) }\ninterface I : A<Int>",
                    kotlin,
                ),
                (
                    "class J implements I { public void put(int x) {} \
                     public void put(Integer x) {} }",
                    java,
                ),
            ],
            &[1],
        ),
        (
            &[
                ("open class A<T : Number> { open fun put(x: T) {} }", kotlin),
                (
                    "class J extends A { public void put(String x) {} \
                     public void put(Number x) {} }",
                    java,
                ),
            ],
            &[1],
        ),
    ] {
        assert_eq!(implementing(sources), expected, "{sources:?}");
    }
    // The setter of a property takes the argument its type variable stands
    // for.
    let property = "interface A<T> { var put: T }";
    let class = "abstract class J implements A<String> { \
                 public void setPut(Number x) {} public void setPut(String x) {} }";
    let (db, files) = workspace(&[(property, kotlin), (class, java)]);
    let found = implementation(db.db(), files[0], at(property, 0));
    let setters: Vec<_> = class.match_indices("setPut").map(|(at, _)| at).collect();
    let found: Vec<_> = found
        .iter()
        .map(|t| usize::from(t.focus_range.start()))
        .collect();
    assert_eq!(found, setters[1..]);
}

/// A type that doesn't resolve is compared as it is written. What a type
/// argument that doesn't resolve stands for isn't known, so navigation shows
/// the method.
#[test]
fn an_unresolved_type_is_compared_as_it_is_written() {
    for (text, expected) in [
        (
            "class A { void put(Missing x) {} } class B extends A { \
             void put(String x) {} void put(Missing x) {} void put(Other x) {} }",
            &[2][..],
        ),
        (
            "class A { void put(String x) {} } class B extends A { \
             void put(Missing x) {} void put(String x) {} }",
            &[2],
        ),
        (
            "class A<T> { void put(T x, int y) {} } class B extends A<Missing> { \
             void put(Missing x, int y) {} void put(Missing x, long y) {} }",
            &[1],
        ),
        (
            "class A<T extends Missing> { void put(T x) {} } class B extends A { \
             void put(String x) {} void put(String x, int y) {} }",
            &[1],
        ),
    ] {
        assert_eq!(java(text), expected, "{text}");
    }
}

/// Find references follows the same relation as go to implementation, in both
/// directions.
#[test]
fn an_overload_below_a_raw_supertype_shares_no_references() {
    let text = "class A<T extends Number> { void put(T x) {} } class B extends A { \
                void put(String x) {} void put(Number x) {} } \
                class C { void f(B b, String s, Integer n) { b.put(s); b.put(n); } }";
    let (db, files) = workspace(&[(text, Language::Java)]);
    let uses = |nth| -> Vec<usize> {
        let symbol = symbol_at(db.db(), files[0], at(text, nth)).unwrap();
        let mut found: Vec<_> = vlie_ide_symbol_queries::find_references(db.db(), &symbol, false)
            .iter()
            .map(|r| r.range.start())
            .collect();
        found.sort_unstable();
        (0..text.matches("put").count())
            .filter(|&nth| found.contains(&at(text, nth)))
            .collect()
    };
    assert_eq!((uses(0), uses(1), uses(2)), (vec![4], vec![3], vec![4]));
}

/// A method that a subclass inherits implements the method of an interface of
/// that subclass by the argument that one gives the interface.
#[test]
fn an_inherited_method_implements_by_the_argument_of_the_subclass() {
    let text = "class A { public void put(String x) {} } interface I<T> { void put(T x); } \
                abstract class B extends A implements I<Integer> {} ";
    for (rest, expected) in [
        ("", 0),
        ("class C extends A implements I<String> {}", 1),
        ("class C extends A implements I {}", 0),
    ] {
        let text = format!("{text}{rest}");
        let (db, files) = workspace(&[(&text, Language::Java)]);
        let view = symbol_view(db.db(), files[0]);
        for nth in [0, 1] {
            let symbol = symbol_at(db.db(), files[0], at(&text, nth)).unwrap();
            let DefKind::Function(method) = symbol else {
                panic!("a method");
            };
            let mut found = FxHashSet::default();
            joined_through_subtypes(db.db(), view, method, |related| {
                found.insert(related.member);
                false
            });
            assert_eq!(found.len(), expected, "{nth} of {text}");
        }
    }
}
