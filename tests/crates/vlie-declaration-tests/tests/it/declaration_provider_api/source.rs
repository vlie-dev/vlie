// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The facts of a class a workspace file declares.

use std::sync::Arc;

use vlie_binary_declarations::Deprecation;
use vlie_declaration_index::{
    ClassViewKey, TypeDecl, declared_nested_type_id, type_decl, type_decl_in,
};
use vlie_declaration_types::{CompanionFact, DeclKind, MemberDeclKind};
use vlie_item_tree::item_tree::{Modifiers, Name, Visibility};
use vlie_salsa::{Db, TestDb, TypeId};

use super::{member_index, named, source_decl, source_id};

fn java(text: &str) -> TestDb {
    let mut db = TestDb::new();
    db.add_java(text);
    db.seal_workspace();
    db
}

fn kotlin(text: &str) -> TestDb {
    let mut db = TestDb::new();
    db.add_kotlin(text);
    db.seal_workspace();
    db
}

/// The declaration of the class `path` names, from the top-level class in.
fn nested<'db>(db: &'db dyn Db, path: &[&str]) -> Arc<TypeDecl> {
    let (outer, rest) = path.split_first().expect("a class");
    let id = rest
        .iter()
        .fold(source_id(db, "", outer), |id: TypeId<'db>, name| {
            declared_nested_type_id(db, id, name).expect("a nested class")
        });
    type_decl(db, id)
}

#[test]
fn only_a_class_that_captures_an_instance_is_inner() {
    let db = java(
        "class C { class In {} static class Nest {} interface I { class InI {} }
          enum E { A; class InE {} } record R(int x) { class InR {} } @interface An { class InAn {} } }",
    );
    let db = db.db();
    for (path, inner) in [
        (&["C"][..], false),
        (&["C", "In"], true),
        (&["C", "Nest"], false),
        // An interface, an enum and a record are static members (JLS 8.1.3),
        // and so is a class an interface declares (JLS 9.5).
        (&["C", "I"], false),
        (&["C", "I", "InI"], false),
        (&["C", "An"], false),
        (&["C", "An", "InAn"], false),
        (&["C", "E"], false),
        (&["C", "E", "InE"], true),
        (&["C", "R"], false),
        (&["C", "R", "InR"], true),
    ] {
        assert_eq!(nested(db, path).is_inner_class(db), inner, "{path:?}");
    }

    let db = kotlin("class C { class Nest; inner class In { inner class Deep }; object O }");
    let db = db.db();
    for (path, inner) in [
        (&["C"][..], false),
        (&["C", "Nest"], false),
        (&["C", "In"], true),
        (&["C", "In", "Deep"], true),
        (&["C", "O"], false),
    ] {
        assert_eq!(nested(db, path).is_inner_class(db), inner, "{path:?}");
    }
}

#[test]
fn a_keyword_or_modifier_decides_the_kind() {
    let db = java("class C { interface I {} enum E {} record R() {} @interface A {} }");
    let db = db.db();
    for (path, kind) in [
        (&["C"][..], DeclKind::Class),
        (&["C", "I"], DeclKind::Interface),
        (&["C", "E"], DeclKind::Enum),
        (&["C", "R"], DeclKind::Record),
        (&["C", "A"], DeclKind::AnnotationDecl),
    ] {
        assert_eq!(nested(db, path).kind(db), kind, "{path:?}");
    }
    let db = kotlin(
        "class C { interface I; fun interface F { fun f() }; enum class E; annotation class A
           object O; companion object; @JvmInline value class V(val x: Int); data class D(val x: Int) }",
    );
    let db = db.db();
    for (path, kind) in [
        (&["C", "I"][..], DeclKind::Interface),
        (&["C", "F"], DeclKind::FunInterface),
        (&["C", "E"], DeclKind::Enum),
        (&["C", "A"], DeclKind::AnnotationDecl),
        (&["C", "O"], DeclKind::Object),
        (&["C", "Companion"], DeclKind::CompanionObject),
        (&["C", "V"], DeclKind::ValueClass),
        (&["C", "D"], DeclKind::Class),
    ] {
        assert_eq!(nested(db, path).kind(db), kind, "{path:?}");
    }
}

#[test]
fn a_companion_is_found_by_its_kind_not_its_name() {
    let fact = |text: &str| {
        let db = kotlin(text);
        let db = db.db();
        let decl = source_decl(db, "", "C");
        let fact = decl.companion_fact(db);
        let name = decl.companion_object_name(db);
        match fact {
            CompanionFact::Declared(declared) => {
                assert_eq!(name.as_ref(), Some(&declared));
                Some(declared.to_string())
            }
            CompanionFact::Absent => {
                assert_eq!(name, None);
                None
            }
            CompanionFact::Unknown => panic!("source is fully known"),
        }
    };
    assert_eq!(
        fact("class C { companion object }").as_deref(),
        Some("Companion")
    );
    assert_eq!(
        fact("class C { object O; companion object Named }").as_deref(),
        Some("Named")
    );
    assert_eq!(fact("class C { object Companion }"), None);
    assert_eq!(fact("class C"), None);
}

#[test]
fn deprecation_comes_from_the_annotation_or_the_doc_comment() {
    let of_class = |text: &str| {
        let db = java(text);
        let db = db.db();
        let decl = source_decl(db, "", "C");
        (decl.deprecation(db), decl.deprecated_by_doc(db))
    };
    let (none, plain, removal) = (
        Deprecation::None,
        Deprecation::Deprecated,
        Deprecation::ForRemoval,
    );
    assert_eq!(of_class("class C {}"), (none, false));
    assert_eq!(of_class("@Deprecated class C {}"), (plain, false));
    assert_eq!(of_class("@java.lang.Deprecated class C {}"), (plain, false));
    assert_eq!(of_class("@q.Deprecated class C {}"), (none, false));
    assert_eq!(of_class("@kotlin.Deprecated class C {}"), (none, false));
    assert_eq!(of_class("@java.util.Deprecated class C {}"), (none, false));
    assert_eq!(
        of_class("@Deprecated(forRemoval = true) class C {}"),
        (removal, false)
    );
    assert_eq!(
        of_class("@Deprecated(forRemoval = false) class C {}"),
        (plain, false)
    );
    assert_eq!(
        of_class("@Deprecated(since = \"9\") class C {}"),
        (plain, false)
    );
    assert_eq!(
        of_class("/** @deprecated gone */ class C {}"),
        (plain, true)
    );
    assert_eq!(of_class("/** deprecated */ class C {}"), (none, false));
    assert_eq!(
        of_class("/** @deprecated gone */ @Deprecated(forRemoval = true) class C {}"),
        (removal, true),
        "the annotation says more than the comment"
    );

    let of_kotlin = |text: &str| {
        let db = kotlin(text);
        let db = db.db();
        source_decl(db, "", "C").deprecation(db)
    };
    assert_eq!(of_kotlin("@Deprecated(\"\") class C"), plain);
    assert_eq!(of_kotlin("@kotlin.Deprecated(\"\") class C"), plain);
    assert_eq!(of_kotlin("@java.lang.Deprecated class C"), plain);
    assert_eq!(of_kotlin("@q.Deprecated class C"), none);
}

#[test]
fn each_kind_of_member_states_its_own_deprecation() {
    let db = java(
        "enum C {
            @Deprecated OLD,
            /** @deprecated gone */ GONE,
            NEW;
            @Deprecated int field;
            /** @deprecated gone */ int doc;
            int current;
            @Deprecated(forRemoval = true) void method() {}
            /** @deprecated gone */ void docMethod() {}
            void plain() {}
            @Deprecated C() {}
            /** @deprecated gone */ C(int x) {}
            C(long x) {}
            @Deprecated class In {}
        }",
    );
    let db = db.db();
    let decl = source_decl(db, "", "C");
    let of = |name: &str| decl.member_deprecation(db, member_index(&decl, db, name));
    for (name, expected) in [
        ("OLD", Deprecation::Deprecated),
        ("GONE", Deprecation::Deprecated),
        ("NEW", Deprecation::None),
        ("field", Deprecation::Deprecated),
        ("doc", Deprecation::Deprecated),
        ("current", Deprecation::None),
        ("method", Deprecation::ForRemoval),
        ("docMethod", Deprecation::Deprecated),
        ("plain", Deprecation::None),
    ] {
        assert_eq!(of(name), expected, "{name}");
    }
    let constructors: Vec<_> = decl
        .members_by_name(db, &Name::new("<init>"))
        .iter()
        .map(|m| decl.member_deprecation(db, m.member_index))
        .collect();
    assert_eq!(
        constructors,
        [
            Deprecation::Deprecated,
            Deprecation::Deprecated,
            Deprecation::None
        ]
    );
    for index in decl.nested_types(db).iter().copied().chain([99]) {
        assert_eq!(decl.member_deprecation(db, index), Deprecation::None);
    }
}

/// kotlinc writes the class file's `Deprecated` attribute for each of these,
/// so javac sees them as deprecated.
#[test]
fn java_sees_the_deprecation_of_a_kotlin_declaration() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "@kotlin.Deprecated(\"\") class C {
             @kotlin.Deprecated(\"\") fun old() {}
             @kotlin.Deprecated(\"\") val x: Int get() = 1
             fun new() {}
             val y: Int get() = 1
         }
         class D",
    );
    let (_, java) = db.add_java("class J {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java);
    let decl = type_decl_in(db, view, source_id(db, "", "C"));
    assert_eq!(decl.deprecation(db), Deprecation::Deprecated);
    for (name, expected) in [
        ("old", Deprecation::Deprecated),
        ("getX", Deprecation::Deprecated),
        ("new", Deprecation::None),
        ("getY", Deprecation::None),
    ] {
        let found = decl.member_deprecation(db, member_index(&decl, db, name));
        assert_eq!(found, expected, "{name}");
    }
    let other = type_decl_in(db, view, source_id(db, "", "D"));
    assert_eq!(other.deprecation(db), Deprecation::None);
}

#[test]
fn a_method_handle_call_is_polymorphic_by_the_shape_of_the_method() {
    let polymorphic = |package: &str, class: &str, method: &str| {
        let mut db = TestDb::new();
        db.add_java(&format!(
            "package {package}; public class {class} {{ {method} }}"
        ));
        db.seal_workspace();
        let db = db.db();
        let name = class.split(['<', ' ']).next().expect("a name");
        let decl = source_decl(db, package, name);
        decl.member_polymorphic_signature(db, member_index(&decl, db, "m"))
    };
    let of = |method: &str| polymorphic("java.lang.invoke", "MethodHandle", method);
    assert!(of("public native Object m(Object... a);"));
    assert!(of("native Object m(java.lang.Object... a);"));
    assert!(of("native Object m(Object[] a);"));
    assert!(polymorphic(
        "java.lang.invoke",
        "VarHandle",
        "native void m(Object... a);"
    ));
    for (case, method) in [
        ("not native", "Object m(Object... a) { return null; }"),
        ("no array", "native Object m(Object a);"),
        ("two parameters", "native Object m(Object f, Object... a);"),
        ("no parameter", "native Object m();"),
        ("another element", "native Object m(String... a);"),
        ("a primitive element", "native Object m(int... a);"),
        ("two dimensions", "native Object m(Object[]... a);"),
        ("another `Object`", "native Object m(q.Object... a);"),
        (
            "its own type variable",
            "native <Object> void m(Object... a);",
        ),
        ("a field", "Object[] m;"),
    ] {
        assert!(!of(method), "{case}");
    }
    let native = "native Object m(Object... a);";
    assert!(!polymorphic("java.lang.invoke", "CallSite", native));
    assert!(!polymorphic("q", "MethodHandle", native));
    assert!(!polymorphic(
        "java.lang.invoke",
        "MethodHandle<Object>",
        native
    ));

    let db = java(
        "package java.lang.invoke; class MethodHandle { static class VarHandle { native Object m(Object... a); } }",
    );
    let db = db.db();
    let outer = source_id(db, "java.lang.invoke", "MethodHandle");
    let inner = declared_nested_type_id(db, outer, "VarHandle").expect("the nested class");
    let decl = type_decl(db, inner);
    assert!(!decl.member_polymorphic_signature(db, member_index(&decl, db, "m")));
    assert!(!decl.member_polymorphic_signature(db, 99));
}

/// Each member as `index name kind visibility`.
fn members(db: &dyn Db, decl: &TypeDecl) -> Vec<String> {
    decl.members(db)
        .iter()
        .map(|member| {
            let params = |params: &[vlie_declaration_types::ParamDecl]| {
                params
                    .iter()
                    .map(|p| {
                        let default = if p.has_default { " =" } else { "" };
                        let vararg = if p.is_vararg { "*" } else { "" };
                        format!("{vararg}{}{default}", p.name)
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let kind = match &member.kind {
                MemberDeclKind::Method {
                    params: p,
                    receiver_type_index,
                    is_default,
                } => format!(
                    "{}fun{}({})",
                    if *is_default { "default " } else { "" },
                    if receiver_type_index.is_some() {
                        " R."
                    } else {
                        ""
                    },
                    params(p)
                ),
                MemberDeclKind::Field { is_const } => format!("field const={is_const}"),
                MemberDeclKind::Property {
                    is_var,
                    has_custom_getter,
                    has_custom_setter,
                    has_delegate,
                    receiver_type_index,
                } => {
                    let mut kind = (if *is_var { "var" } else { "val" }).to_owned();
                    for (set, mark) in [
                        (*has_custom_getter, " get"),
                        (*has_custom_setter, " set"),
                        (*has_delegate, " by"),
                        (receiver_type_index.is_some(), " R."),
                    ] {
                        if set {
                            kind.push_str(mark);
                        }
                    }
                    if let Some(setter) = member.setter_visibility {
                        kind.push_str(&format!(" {setter:?}-set"));
                    }
                    kind
                }
                MemberDeclKind::Constructor { params: p } => format!("constructor({})", params(p)),
                MemberDeclKind::EnumConstant => "constant".to_owned(),
            };
            assert!(member.source_location.is_some());
            format!(
                "{} {} {kind} {:?}",
                member.member_index, member.name, member.visibility
            )
        })
        .collect()
}

#[test]
fn members_keep_their_position_and_their_written_form() {
    let db = java(
        "interface C {
            int F = 1;
            class In {}
            void m(int first, String... rest);
            default void d() {}
        }",
    );
    let db = db.db();
    let decl = source_decl(db, "", "C");
    assert_eq!(
        members(db, &decl),
        [
            "0 F field const=false Public",
            "2 m fun(first, *rest) Public",
            "3 d default fun() Public",
        ]
    );
    assert_eq!(decl.nested_types(db).as_ref(), [1]);
    assert_eq!(decl.member_param_count(db, 2), Some(2));
    assert_eq!(decl.member_param_count(db, 0), None);
    assert_eq!(decl.member_param_count(db, 9), None);

    let db = kotlin(
        "enum class C private constructor(seed: Int = 0) {
            A { };
            private val a = 1
            var b: Int = 1
                get() = field
                internal set(value) { field = value }
            val Int.c get() = 1
            val d by lazy { 1 }
            protected fun Int.f(x: Int = 1, vararg rest: Int) {}
            typealias T = Int
            init { }
            private constructor(x: String) : this(1)
        }",
    );
    let db = db.db();
    let decl = source_decl(db, "", "C");
    assert_eq!(
        members(db, &decl),
        [
            "0 <init> constructor(seed =) Private",
            "1 A constant Public",
            "2 a val Private",
            "3 b var get set Internal-set Public",
            "4 c val get R. Public",
            "5 d val by Public",
            "6 f fun R.(x =, *rest) Protected",
            "9 <init> constructor(x) Private",
            // Each Kotlin enum class has these three.
            "10 values fun() Public",
            "11 valueOf fun(value) Public",
            "12 entries val Public",
        ]
    );
    let constant = decl.member(db, 1).expect("the constant");
    assert_eq!(constant.modifiers, Modifiers::STATIC | Modifiers::FINAL);
    assert!(decl.member(db, 7).is_none(), "an alias is no member");
    assert!(decl.member(db, 8).is_none(), "an initializer is no member");
}

#[test]
fn bounds_resolve_in_the_scope_of_the_class() {
    let mut db = TestDb::new();
    db.add_java(
        "package p; class C<T extends A & I, U extends T, V extends Gone, W> {
            class A {}
            class In<X extends A, Y extends U> {} }
         class A {} interface I {}",
    );
    db.seal_workspace();
    let db = db.db();
    let bounds =
        |decl: &TypeDecl, index| named(db, decl.type_param_bounds(db, index).iter().copied());
    let outer = source_decl(db, "p", "C");
    assert_eq!(bounds(&outer, 0), ["p.A", "p.I"]);
    assert!(bounds(&outer, 1).is_empty(), "a type parameter is no class");
    assert!(bounds(&outer, 2).is_empty());
    assert!(bounds(&outer, 3).is_empty());
    assert!(bounds(&outer, 4).is_empty());
    let inner = declared_nested_type_id(db, source_id(db, "p", "C"), "In").expect("In");
    let inner = type_decl(db, inner);
    // The member class `C.A` hides the package's (JLS 6.4.1).
    assert_eq!(bounds(&inner, 0), ["p.C.A"]);
    assert!(bounds(&inner, 1).is_empty());
}

#[test]
fn type_parameters_keep_their_annotations_and_variance() {
    let db = kotlin(
        "annotation class Mark
         class C<@Mark out T : Any, in U, V>",
    );
    let db = db.db();
    let decl = source_decl(db, "", "C");
    let parameters = decl.type_params(db);
    let shape: Vec<_> = parameters
        .iter()
        .map(|p| {
            format!(
                "{} {:?} {}",
                p.name,
                p.variance,
                super::shown(&p.bounds).join("&")
            )
        })
        .collect();
    assert_eq!(
        shape,
        ["T Covariant Any!", "U Contravariant ", "V Invariant "]
    );
    let marks = |index| {
        decl.type_param_annotations(db, index)
            .iter()
            .map(|a| a.name.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(marks(0), ["Mark"]);
    assert!(marks(1).is_empty() && marks(3).is_empty());
}

#[test]
fn a_source_class_knows_where_it_is_declared() {
    let db = java("package p; protected abstract class C { } @Mark class D {}");
    let db = db.db();
    let decl = source_decl(db, "p", "C");
    assert_eq!(decl.visibility(db), Visibility::Protected);
    assert!(decl.modifiers(db).contains(Modifiers::ABSTRACT));
    assert!(decl.annotations(db).is_empty());
    let other = source_decl(db, "p", "D");
    assert_eq!(other.visibility(db), Visibility::PackagePrivate);
    assert_eq!(other.annotations(db).len(), 1);
    let location = |decl: &TypeDecl| decl.source_location(db).expect("a location");
    assert_eq!(location(&decl).file, location(&other).file);
    assert_ne!(location(&decl), location(&other));
    assert!(decl.class_copy().is_none() && decl.class_stub().is_none());
}

#[test]
fn a_kotlin_member_has_an_api_version_and_a_java_one_has_none() {
    let text = "class C {
        @SinceKotlin(\"2.1\") fun f() {}
        @SinceKotlin(\"2.2\") val p: Int = 1
        @SinceKotlin(\"1.9\") constructor()
        fun g() {}
        @SinceKotlin(\"2.3\") class In
    }";
    let db = kotlin(text);
    let db = db.db();
    let decl = source_decl(db, "", "C");
    let since = |decl: &TypeDecl, index| {
        decl.member_kotlin_api_availability(db, index)
            .property
            .map(|v| (v.major, v.minor))
    };
    let all: Vec<_> = (0..6).map(|index| since(&decl, index)).collect();
    assert_eq!(
        all,
        [Some((2, 1)), Some((2, 2)), Some((1, 9)), None, None, None]
    );
    let inner = nested(db, &["C", "In"]);
    let class = inner.kotlin_api_availability(db).property.expect("a bound");
    assert_eq!((class.major, class.minor), (2, 3));

    let db = java("@SinceKotlin(\"2.1\") class C { @SinceKotlin(\"2.1\") void f() {} }");
    let db = db.db();
    let decl = source_decl(db, "", "C");
    assert_eq!(decl.kotlin_api_availability(db).property, None);
    assert_eq!(decl.member_kotlin_api_availability(db, 0).property, None);
}
