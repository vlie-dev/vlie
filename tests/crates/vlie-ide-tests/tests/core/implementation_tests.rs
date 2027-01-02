// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::prelude::*;
use vlie_test_mocks::TestDb;

use vlie_ide_navigation_targets::navigation_ext::type_definition;
use vlie_ide_symbol_queries::implementation::*;

fn at(text: &str, needle: &str, nth: usize) -> TextSize {
    TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
}

fn starts(targets: &[NavTarget]) -> Vec<TextSize> {
    targets.iter().map(|t| t.focus_range.start()).collect()
}

fn in_workspace(destinations: Vec<Destination>) -> Vec<NavTarget> {
    destinations
        .into_iter()
        .map(|d| match d {
            Destination::Workspace(t) => t,
            Destination::Library(l) => panic!("a library destination: {l:?}"),
        })
        .collect()
}

#[test]
fn a_type_definition_follows_the_expression_and_the_declaration() {
    let text = "class Box {}\nclass A { Box field; Box make() { return field; } \
                void f() { Box local = make(); local.hashCode(); } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    let box_at = at(text, "Box", 0);
    for (needle, nth) in [
        ("field", 0),
        ("field", 1),
        ("make", 0),
        ("make", 1),
        ("local", 1),
    ] {
        assert_eq!(
            starts(&in_workspace(type_definition(
                db.db(),
                file,
                at(text, needle, nth)
            ))),
            [box_at],
            "{needle} #{nth}"
        );
    }
}

/// REQ-8607: type definition answers on a local's, a parameter's and a
/// for-each variable's own name, as on their uses.
#[test]
fn a_type_definition_answers_on_a_local_declaration() {
    let text = "class Box {}\nclass A { void f(Box param) { Box local = param; \
                for (Box each : new Box[0]) {} } }";
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    db.seal_workspace();
    for needle in ["param)", "local", "each"] {
        assert_eq!(
            starts(&in_workspace(type_definition(
                db.db(),
                file,
                at(text, needle, 0)
            ))),
            [at(text, "Box", 0)],
            "{needle}"
        );
    }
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
        let mut db = vlie_test_mocks::TestDb::new();
        let file = db.add_file_lang(text, vlie_salsa::Language::Kotlin).0;
        db.seal_workspace();
        let found = starts(&implementation(db.db(), file, at(text, "x", 0)));
        assert_eq!(found, [at(text, "x", 1)], "{text}");
    }
}

/// REQ-9850, REQ-8608: a class declared in a method body implements the
/// type and its methods.
#[test]
fn implementations_include_local_classes() {
    use vlie_salsa::Language::{Java, Kotlin};
    for (language, text) in [
        (
            Java,
            "interface Shape { void draw(); }\n\
             class User { void f() { class Local implements Shape { public void draw() {} } } }",
        ),
        (
            Kotlin,
            "interface Shape { fun draw() }\n\
             fun f() { class Local : Shape { override fun draw() {} } }\n",
        ),
    ] {
        let mut db = vlie_test_mocks::TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let found = starts(&implementation(db.db(), file, at(text, "Shape", 0)));
        assert_eq!(found, [at(text, "Local", 0)], "{language:?}");
        let found = starts(&implementation(db.db(), file, at(text, "draw", 0)));
        assert_eq!(found, [at(text, "draw", 1)], "{language:?}");

        let shape = vlie_ide_symbol_queries::type_at(db.db(), file, at(text, "Shape", 0)).unwrap();
        let items: Vec<_> = vlie_ide_symbol_queries::subtypes(db.db(), shape)
            .into_iter()
            .filter_map(|t| vlie_ide_navigation_targets::navigation_ext::type_item(db.db(), t))
            .collect();
        assert_eq!(items.len(), 1, "{language:?}");
        assert_eq!(items[0].name, "Local");
        assert!(items[0].symbol.is_none());
        // The item's selection finds the class again, and its supertypes.
        let local =
            vlie_ide_symbol_queries::hierarchy::body_class_at(db.db(), file, at(text, "Local", 0))
                .unwrap();
        assert_eq!(
            vlie_ide_symbol_queries::supertypes(db.db(), local).last(),
            Some(&shape)
        );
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

/// The class file of the abstract class `name`, which extends
/// `superclass`, with `<T> void put(T)` and `<T extends p.S> void get(T)`.
fn generic_class_file(name: &str, superclass: &str) -> Vec<u8> {
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 12];
    let mut utf8 = |text: &str| {
        out.push(1);
        out.extend(u16::try_from(text.len()).unwrap().to_be_bytes());
        out.extend(text.as_bytes());
    };
    for text in [
        "Signature",
        "put",
        "(Ljava/lang/Object;)V",
        "<T:Ljava/lang/Object;>(TT;)V",
        "get",
        "(Lp/S;)V",
        "<T:Lp/S;>(TT;)V",
        name,
        superclass,
    ] {
        utf8(text);
    }
    out.extend([7, 0, 8, 7, 0, 9]);
    // A public abstract class without interfaces and fields.
    out.extend([0x04, 0x21, 0, 10, 0, 11, 0, 0, 0, 0, 0, 2]);
    for method in [2, 5] {
        out.extend([0x04, 0x01, 0, method, 0, method + 1]);
        out.extend([0, 1, 0, 1, 0, 0, 0, 2, 0, method + 2]);
    }
    out.extend([0, 0]);
    out
}

/// The type variables of a library's generic method are read from its
/// class file, so its erasure or a like method overrides it there too.
#[test]
fn a_library_generic_method_is_overridden_by_its_erasure_alone() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("p")).unwrap();
    for (name, superclass) in [("p/Sink", "java/lang/Object"), ("p/Mid", "p/Sink")] {
        let path = dir.path().join(format!("{name}.class"));
        std::fs::write(path, generic_class_file(name, superclass)).unwrap();
    }
    let text = "package p;\nclass S {}\n\
                abstract class B extends Sink { void put(S v) {} void get(S v) {} }\n\
                abstract class C extends Sink { void put(Object v) {} void get(Object v) {} }\n\
                abstract class D extends Sink { <U> void put(U v) {} <U extends S> void get(U v) {} }\n\
                class User { void f(Sink s, Mid m) { s.put(null); s.get(null); m.put(null); } }";
    let mut db = TestDb::new();
    let file = db.add_file_at("src/p/S.java", text, Language::Java).0;
    db.seal_workspace();
    let entry = vlie_salsa::JarEntry::new(dir.path().to_path_buf(), [9; 16]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "put", 3))),
        [at(text, "put", 1), at(text, "put", 2)]
    );
    assert_eq!(
        starts(&implementation(db.db(), file, at(text, "get", 3))),
        [at(text, "get", 0), at(text, "get", 2)]
    );
    let symbol = symbol_at(db.db(), file, at(text, "put", 4)).unwrap();
    let above = overridden(db.db(), symbol_view(db.db(), file), symbol);
    assert_eq!(above.len(), 1, "Mid.put overrides Sink.put");
}

#[test]
fn type_definition_handles_multidimensional_arrays_and_top_level_kotlin() {
    let java = "class Box {}\n\
                class A {\n\
                  Box[][] grid;\n\
                  void f() {\n\
                    class L { Box item; Box read() { return item; } }\n\
                    Object o = new Object() { Box anonItem; };\n\
                  }\n\
                }";
    let mut db = TestDb::new();
    let file = db.add_java(java).0;
    db.seal_workspace();
    let box_at = at(java, "Box", 0);
    for needle in ["grid", "item", "anonItem"] {
        assert_eq!(
            starts(&in_workspace(type_definition(
                db.db(),
                file,
                at(java, needle, 0)
            ))),
            [box_at],
            "{needle}"
        );
    }

    let kt =
        "class Box\nfun make(): Box = Box()\nval declared: Box = Box()\nval inferred = Box()\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(kt).0;
    db.seal_workspace();
    let box_at = at(kt, "Box", 0);
    for needle in ["make", "declared", "inferred"] {
        assert_eq!(
            starts(&in_workspace(type_definition(
                db.db(),
                file,
                at(kt, needle, 0)
            ))),
            [box_at],
            "{needle}"
        );
    }
}
