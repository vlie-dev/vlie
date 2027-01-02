// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_ide_symbol_queries::implementation::*;
use vlie_ide_symbol_queries::navigation::{NavTarget, symbol_view};
use vlie_ide_symbol_queries::symbol_at;
use vlie_test_mocks::TestDb;

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::of(&text[..text.match_indices(needle).nth(nth).unwrap().0])
}

fn starts(targets: &[NavTarget]) -> Vec<TextSize> {
    targets.iter().map(|t| t.focus_range.start()).collect()
}

#[test]
fn property_override_implements_java_getter() {
    let java = "package p; public interface Named { String getName(); }";
    let kt = "package p\nclass User(override val name: String) : Named";
    let mut db = TestDb::new();
    let (java_file, _) = db.add_java(java);
    let (_, kt_id) = db.add_kotlin(kt);
    db.seal_workspace();
    let targets = implementation(db.db(), java_file, at(java, "getName", 0));
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].file, kt_id);
    assert_eq!(targets[0].focus_range.start(), at(kt, "name", 0));
}

#[test]
fn non_overridable_members_do_not_search_subtypes() {
    use parking_lot::Mutex;
    use rowan::TextRange;
    use std::sync::Arc;
    use vlie_ide_symbol_queries::references::{Reference, ReferenceKind, find_references};

    let at = |text: &str, name: &str, nth| {
        TextSize::from(text.match_indices(name).nth(nth).unwrap().0 as u32)
    };
    for (text, kotlin, name) in [
        (
            "class A { private void secret() {} void use() { secret(); } }",
            false,
            "secret",
        ),
        (
            "class A { static void secret() {} void use() { secret(); } }",
            false,
            "secret",
        ),
        (
            "class A { private fun secret() {} fun use() { secret() } }",
            true,
            "secret",
        ),
    ] {
        let logs = Arc::new(Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let (file, id) = if kotlin {
            db.add_kotlin(text)
        } else {
            db.add_java(text)
        };
        db.add_java("class Other { void secret() {} }");
        db.seal_workspace();
        let symbol = symbol_at(db.db(), file, at(text, name, 0)).unwrap();
        *logs.lock() = Some(Vec::new());
        let found = find_references(db.db(), &symbol, false);
        let ran = logs.lock().take().unwrap();
        assert_eq!(
            found,
            [Reference {
                file: id,
                range: TextRange::at(at(text, name, 1), TextSize::of(name)),
                kind: ReferenceKind::Read
            }]
        );
        assert!(
            !ran.iter()
                .any(|e| e.contains("workspace_spelled_subtypes") || e.contains("body_subtypes")),
            "{ran:?}"
        );
    }
}

#[test]
fn implementations_are_subtypes_and_overriders() {
    let text = "interface Shape<T> { void draw(T on); void size(int n); }\n\
                class Square implements Shape<String> { public void draw(String on) {} \
                public void size(long n) {} }\n\
                class Big extends Square { public void draw(String on) {} }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "Shape", 0))),
        [at(text, "Square", 0), at(text, "Big", 0)]
    );
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "draw", 0))),
        [at(text, "draw", 1), at(text, "draw", 2)]
    );
    // `size(long)` overloads `size(int)`; it doesn't override it.
    assert!(implementation(db.db(), file, at(text, "size", 0)).is_empty());
}

/// REQ-8608: a property of a local class's primary constructor overrides
/// like one in its body, with or without a body.
#[test]
fn a_local_class_header_property_implements() {
    for text in [
        "interface HasX { val x: Int }\nfun f() { class Local(override val x: Int) : HasX }\n",
        "interface HasX { val x: Int }\n\
         fun f() { class Local(override val x: Int) : HasX { fun g() = x } }\n",
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, vlie_salsa::Language::Kotlin).0;
        db.seal_workspace();
        let found = starts(&implementation(db.db(), file, at(text, "x", 0)));
        assert_eq!(found, [at(text, "x", 1)], "{text}");
    }
}

/// REQ-8608: an anonymous class implements its supertype and overrides
/// its methods, as a named subclass does, and an overload in it doesn't.
#[test]
fn implementations_include_anonymous_classes() {
    let text = "interface Greeter { void hi(); }\n\
                class U {\n  Greeter g = new Greeter() { public void hi() {} void hi(int n) {} };\n}";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert_eq!(
        implementation(db.db(), file, at(text, "Greeter", 0)).len(),
        1,
        "the anonymous class"
    );
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "hi", 0))),
        [at(text, "hi", 1)]
    );
    let arrays = "interface Sink { void accept(byte[] b); }\n\
                  class U {\n  Sink s = new Sink() { public void accept(byte[] b) {} };\n}";
    let mut db = TestDb::new();
    let file = db.add_java(arrays).0;
    db.seal_workspace();
    assert_eq!(
        starts(&implementation(db.db(), file, at(arrays, "accept", 0))),
        [at(arrays, "accept", 1)],
        "an array parameter"
    );
}

/// JLS 8.4.8.1: an anonymous class's method overrides by the erasure of
/// the types its file's imports resolve, so a class of the same simple
/// name from another package is an overload, and a type variable of
/// the supertype stands for the argument the anonymous class gives it.
#[test]
fn an_anonymous_override_resolves_its_parameter_types() {
    let mut db = TestDb::new();
    let (_, _) = db.add_file_at(
        "a/Item.java",
        "package a;\npublic class Item {}",
        vlie_salsa::Language::Java,
    );
    let (_, _) = db.add_file_at(
        "b/Item.java",
        "package b;\npublic class Item {}",
        vlie_salsa::Language::Java,
    );
    let api = "package a;\npublic interface Sink<T> { void take(Item i); void put(T t); }";
    let (api_file, _) = db.add_file_at("a/Sink.java", api, vlie_salsa::Language::Java);
    let user = "package c;\nimport a.Sink;\nimport a.Item;\nclass S {}\nclass N {}\n\
                class U {\n  class Item {}\n  Sink<S> one = new Sink<S>() {\n    \
                public void take(b.Item i) {}\n    public void put(S t) {}\n  };\n  \
                Sink<S> two = new Sink<S>() {\n    \
                public void take(a.Item i) {}\n    public void put(N t) {}\n  };\n  Sink<S> three = new Sink<S>() { public void take(Item i) {} };\n}";
    let (_, user_id) = db.add_file_at("c/U.java", user, vlie_salsa::Language::Java);
    db.seal_workspace();
    let found = |needle: &str| -> Vec<(vlie_core::FileId, TextSize)> {
        implementation(db.db(), api_file, at(api, needle, 0))
            .iter()
            .map(|t| (t.file, t.focus_range.start()))
            .collect()
    };
    assert_eq!(found("take"), [(user_id, at(user, "take", 1))]);
    assert_eq!(found("put"), [(user_id, at(user, "put", 0))]);
}

/// BUG-0838, JLS 8.4.8.1: a method of a subclass of `A<String>`
/// overrides `A<T>.put(T)` only when it takes a `String`, so an overload
/// taking an `Integer` is no implementation of it.
#[test]
fn an_overload_in_a_parameterized_subclass_overrides_nothing() {
    let text = "class S {}\nclass N {}\nclass A<T> { void put(T value) {} }\n\
                class B extends A<S> { void put(N value) {} }\n\
                class C extends A<S> { void put(S value) {} }\n\
                class D<U> extends A<U> { void put(U value) {} }\n\
                class E<U> extends A<S> { void put(N value) {} }\n\
                class F<U> extends A<S> { void put(S value) {} }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "put", 0))),
        [at(text, "put", 2), at(text, "put", 3), at(text, "put", 5)]
    );
}

/// An array of a type variable stands for an array of its argument.
#[test]
fn a_method_that_takes_an_array_of_the_type_argument_overrides() {
    let text = "class S {}\nclass N {}\nclass A<T> { void put(T[] value) {} }\n\
                class B extends A<S> { void put(N[] value) {} }\n\
                class C extends A<S> { void put(S[] value) {} }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "put", 0))),
        [at(text, "put", 2)]
    );
}

#[test]
fn kotlin_body_class_overrides_methods_with_primitive_parameters() {
    let text = "interface Adder { fun add(x: Int, ys: IntArray) }\n\
                fun f() {\n\
                  val o = object : Adder { override fun add(x: Int, ys: IntArray) {} }\n\
                  class Local : Adder { override fun add(x: Int, ys: IntArray) {} }\n\
                }\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "add", 0))),
        [at(text, "add", 1), at(text, "add", 2)]
    );
}

#[test]
fn kotlin_overrides_match_substituted_generic_array_parameters() {
    let text = "class Box\n\
                class Other\n\
                interface I<T> { fun take(a: Array<T>) }\n\
                class GoodInt : I<Int> { override fun take(a: Array<Int>) {} }\n\
                class GoodBox : I<Box> { override fun take(a: Array<Box>) {} }\n\
                class Wrong : I<Box> { fun take(a: Array<Other>) {} }\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "take", 0))),
        [at(text, "take", 1), at(text, "take", 2)]
    );
}

/// Kotlin reads a Java `Integer` as `Int!`, which a parameter of type
/// `Int` overrides as `Int?` does.
#[test]
fn a_kotlin_primitive_overrides_a_java_box() {
    let java = "package p;\npublic interface J { void take(Integer x); }";
    let kotlin = "package p\n\
                  class A : J { override fun take(x: Int) {} }\n\
                  class B : J { override fun take(x: Int?) {} }\n\
                  class C : J { fun take(x: Long) {} }\n\
                  val o = object : J { override fun take(x: Int) {} }\n";
    let mut db = TestDb::new();
    let file = db.add_file_at("src/p/J.java", java, Language::Java).0;
    db.add_file_at("src/p/K.kt", kotlin, Language::Kotlin);
    db.add_file_at(
        "src/java/lang/Integer.java",
        "package java.lang;\npublic class Integer {}",
        Language::Java,
    );
    db.seal_workspace();
    assert_eq!(
        starts(&implementation(db.db(), file, at(java, "take", 0))),
        [
            at(kotlin, "take", 0),
            at(kotlin, "take", 1),
            at(kotlin, "take", 3)
        ]
    );
}

/// The receiver of an extension is a parameter of the method, in an
/// object expression as in a class.
#[test]
fn an_object_expression_overrides_an_extension() {
    let text = "class Box\nclass Other\n\
                interface I { fun Box.run(x: Int) }\n\
                class A : I { override fun Box.run(x: Int) {} }\n\
                val o = object : I { override fun Box.run(x: Int) {} }\n\
                val p = object : I { fun Other.run(x: Int) {} }\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "run", 0))),
        [at(text, "run", 1), at(text, "run", 2)]
    );
}

/// A method overrides a generic one with the same type variables or with
/// its erasure (JLS 8.4.2), and any other parameter type overloads it.
#[test]
fn a_generic_method_is_overridden_by_its_erasure_alone() {
    let text = "class S {}\n\
                class A { <T> void put(T value) {} <T extends S> void get(T value) {} }\n\
                class B extends A { void put(S value) {} void get(S value) {} }\n\
                class C extends A { void put(Object value) {} void get(Object value) {} }\n\
                class D extends A { <U> void put(U v) {} <U extends S> void get(U v) {} }\n\
                class E { Object o = new A() { void put(S value) {} void get(S value) {} }; }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "put", 0))),
        [at(text, "put", 2), at(text, "put", 3)]
    );
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "get", 0))),
        [at(text, "get", 1), at(text, "get", 3), at(text, "get", 4)]
    );
}

/// The body of an enum constant is a class that extends its enum (JLS
/// 8.9.1), so its members implement what the enum and its interfaces
/// declare, in an enum of a body as well.
#[test]
fn an_enum_constant_body_implements_its_enum() {
    let java = "interface I { void g(); }\n\
                enum E implements I {\n\
                  FIRST { void f() {} public void g() {} },\n\
                  @Deprecated SECOND(1) { void f() {} public void g() {} };\n\
                  E(int... n) {} abstract void f();\n}\n\
                class C { void m() { enum L { X { void h() {} }; abstract void h(); } } }";
    let kotlin = "interface I { fun g() }\n\
                  enum class E(n: Int = 0) : I {\n\
                    FIRST { override fun f() {}\n override fun g() {} },\n\
                    @Deprecated(\"\") SECOND(1) { override fun f() {}\n override fun g() {} };\n\
                    abstract fun f()\n}\n";
    for (text, language) in [(java, Language::Java), (kotlin, Language::Kotlin)] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let found = |needle, nth| {
            let mut found = starts(&implementation(db.db(), file, at(text, needle, nth)));
            found.sort_unstable();
            found
        };
        assert_eq!(found("f()", 2), [at(text, "f()", 0), at(text, "f()", 1)]);
        assert_eq!(found("g()", 0), [at(text, "g()", 1), at(text, "g()", 2)]);
        let constants = [at(text, "{", 2), at(text, "{", 5)];
        assert_eq!(found("E", 0), constants, "{language:?}");
        if language == Language::Java {
            assert_eq!(found("h()", 1), [at(text, "h()", 0)]);
        }
    }
}

/// Every Kotlin type has the members of `Any`, though an interface
/// states no superclass.
#[test]
fn a_kotlin_interface_is_related_to_any() {
    let text = "interface A\ninterface B : A\nclass C\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let view = symbol_view(db.db(), file);
    for name in ["A", "B", "C"] {
        let Some(DefKind::Type(class)) = symbol_at(db.db(), file, at(text, name, 0)) else {
            panic!("{name} is a class");
        };
        let roots = related_classes(db.db(), view, class)
            .into_iter()
            .filter(|(_, class)| {
                let name = class.fqn(db.db());
                name.package == "kotlin" && *name.class_path == ["Any"]
            })
            .count();
        assert_eq!(roots, 1, "{name}");
    }
}

#[test]
fn joined_override_families_visit_inherited_implementations_and_stop_early() {
    use rustc_hash::FxHashSet;
    let text = "class A { public void put(String x) {} } interface I<T> { void put(T x); } interface J { void put(String x); } interface Unrelated { void put(Integer x); } class B extends A implements I<String> {} class C extends A implements J {} class D extends A { public void put(String x) {} }";
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package java.lang; public class String {}");
    fixture.add_java("package java.lang; public class Integer {}");
    let (file, _) = fixture.add_java(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let view = symbol_view(db, file);
    let methods = [0, 1, 2, 3, 4].map(|nth| symbol_at(db, file, at(text, "put(", nth)).unwrap());
    let DefKind::Function(base) = methods[0] else {
        panic!("expected a method");
    };
    let family = connected_family(db, view, methods[0]);
    assert!(family.members.first().copied() == Some(methods[0]));
    assert!(family.certain);
    assert!(
        family.members.into_iter().collect::<FxHashSet<_>>()
            == FxHashSet::from_iter([methods[0], methods[1], methods[2], methods[4]])
    );
    let mut visited = Vec::new();
    assert!(joined_through_subtypes(db, view, base, |member| {
        visited.push(member.member);
        true
    }));
    assert_eq!(visited.len(), 1);
    assert!(matches!(visited[0], found if found == methods[1] || found == methods[2]));
    assert!(implements_through_subtype(db, view, base));
    let DefKind::Function(other) = methods[3] else {
        panic!("expected method");
    };
    assert!(!implements_through_subtype(db, view, other));
    assert!(is_implemented(db, view, &methods[0]));
    assert!(!is_implemented(db, view, &methods[3]));
    let above = related_above(db, view, methods[4]);
    assert_eq!(above.len(), 1);
    assert!(above[0].certain && above[0].member == methods[0]);
    assert!(
        overriders_declared_in(db, view, methods[0])
            .iter()
            .map(|member| member.member)
            .collect::<Vec<_>>()
            == [methods[4]]
    );
}

#[test]
fn functional_interface_queries_include_subinterfaces_with_one_remaining_abstract_method() {
    let mut fixture = TestDb::new();
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package java.lang; public class String {}");
    fixture.add_java("package java.lang; public class Integer {}");
    let java = "interface Single { void run(); } interface Multiple { void first(); void second(); } interface Reduced extends Multiple { default void second() {} } interface Separate { void first(); void second(); } class Concrete { void run() {} }";
    let kotlin = "fun interface Callback { fun invoke() }\ninterface PairMethods { fun first(); fun second() }\nclass KotlinConcrete";
    let (java_file, _) = fixture.add_java(java);
    let (kt_file, _) = fixture.add_kotlin(kotlin);
    fixture.seal_workspace();
    let db = fixture.db();
    for (file, source, name, expected) in [
        (java_file, java, "Single", true),
        (java_file, java, "Multiple", true),
        (java_file, java, "Reduced", true),
        (java_file, java, "Separate", false),
        (java_file, java, "Concrete", false),
        (kt_file, kotlin, "Callback", true),
        (kt_file, kotlin, "PairMethods", false),
        (kt_file, kotlin, "KotlinConcrete", false),
    ] {
        let DefKind::Type(class) = symbol_at(db, file, at(source, name, 0)).unwrap() else {
            panic!("expected type {name}");
        };
        assert_eq!(
            has_functional_interface(db, symbol_view(db, file), class),
            expected,
            "{name}"
        );
    }
}

#[test]
fn hypothetical_member_rename_sees_static_hiding_but_override_queries_do_not() {
    let text = "class Base { public static void original(int value) {} private void hidden(int value) {} } class Child extends Base { public static void target(int value) {} public void target(long value) {} private void hidden(int value) {} } class Other { public static void target(int value) {} }";
    let (mut fixture, file) = TestDb::single_java(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let view = symbol_view(db, file);
    let original = symbol_at(db, file, at(text, "original(", 0)).unwrap();
    let target = symbol_at(db, file, at(text, "target(", 0)).unwrap();
    let private = symbol_at(db, file, at(text, "hidden(", 0)).unwrap();
    assert!(overriders(db, view, original).is_empty());
    assert!(overriders(db, view, private).is_empty());
    assert!(related_above(db, view, target).is_empty());
    assert!(replaced_under(db, view, original, "target") == [target]);
    assert!(replaced_under(db, view, private, "target").is_empty());
}
