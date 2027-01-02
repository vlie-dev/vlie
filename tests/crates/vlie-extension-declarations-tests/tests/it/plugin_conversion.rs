// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The members a plugin returns as members of the Java class it read.

use vlie_extension_abi::{self as api, Member};
use vlie_type_model::constant::Constant;

use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::{Annotation, ClassItem, MemberItem};

use crate::support::*;

/// What a plugin's `member` becomes in `class C`, or the plugin's failure.
fn converted(member: Member) -> Result<String, String> {
    converted_in("@p.Gen class C {}", member)
}

fn converted_in(source: &str, member: Member) -> Result<String, String> {
    let run = plugins(source, [members([member])]);
    let mut failures = run.failures();
    if let Some(failure) = failures.pop() {
        assert!(run.declarations().synthetic_members().is_empty());
        return Err(failure);
    }
    Ok(run.members("C").pop().expect("the plugin's member"))
}

#[test]
fn a_type_keeps_its_shape_and_nullness() {
    let bounded = |direction, ty| api::Type::Wildcard {
        bound: Some((direction, Box::new(ty))),
    };
    let with = |nullable| api::Type::Class {
        name: "a.b.T".into(),
        args: Vec::new(),
        nullable,
    };
    for (ty, expected) in [
        (ty("String"), "String"),
        (ty("java.util.List"), "java.util.List"),
        (
            generic("Map", &[ty("K"), generic("List", &[ty("V")])]),
            "Map<K, List<V>>",
        ),
        (with(api::Nullness::NotNull), "a.b.T!"),
        (with(api::Nullness::Nullable), "a.b.T?"),
        (with(api::Nullness::Unknown), "a.b.T"),
        (array(array(prim("int"))), "int[][]"),
        (
            api::Type::Array {
                element: Box::new(with(api::Nullness::NotNull)),
                nullable: api::Nullness::Nullable,
            },
            "a.b.T![]?",
        ),
        (
            generic("List", &[api::Type::Wildcard { bound: None }]),
            "List<?>",
        ),
        (
            generic("List", &[bounded(api::WildcardBound::Extends, ty("A"))]),
            "List<? extends A>",
        ),
        (
            generic("List", &[bounded(api::WildcardBound::Super, ty("A"))]),
            "List<? super A>",
        ),
        (api::Type::Intersection(vec![ty("A"), ty("B")]), "A & B"),
        (api::Type::Other, "<error>"),
    ] {
        assert_eq!(
            converted(Member::Field(field("f", ty.clone()))),
            Ok(format!("private {expected} f")),
            "{ty:?}"
        );
    }
}

#[test]
fn each_primitive_name_is_its_type_and_another_name_fails() {
    for name in api::PRIMITIVES {
        assert_eq!(
            converted(Member::Field(field("f", prim(name)))),
            Ok(format!("private {name} f"))
        );
    }
    for name in ["Int", "string", ""] {
        assert_eq!(
            converted(Member::Field(field("f", prim(name)))),
            Err(format!("one: `{name}` names no primitive type"))
        );
    }
}

/// A function type is no Java type, at any depth of any place a type goes.
#[test]
fn a_function_type_fails_wherever_a_plugin_writes_it() {
    let function = api::Type::Function {
        receiver: None,
        params: Vec::new(),
        ret: Box::new(prim("int")),
        suspend: false,
        kind: api::FunctionKind::Function,
        nullable: api::Nullness::Unknown,
    };
    let wildcard = api::Type::Wildcard {
        bound: Some((api::WildcardBound::Extends, Box::new(function.clone()))),
    };
    let bounded = [type_param("T", std::slice::from_ref(&function))];
    let as_class = |class: api::NestedClassOut| Member::NestedClass(class);
    for (place, member) in [
        ("a field", Member::Field(field("f", function.clone()))),
        (
            "an element",
            Member::Field(field("f", array(function.clone()))),
        ),
        (
            "an argument",
            Member::Field(field("f", generic("List", &[wildcard]))),
        ),
        (
            "an intersection",
            Member::Field(field(
                "f",
                api::Type::Intersection(vec![ty("A"), function.clone()]),
            )),
        ),
        (
            "a result",
            Member::Method(api::MethodOut {
                returns: function.clone(),
                ..method("m", &[])
            }),
        ),
        (
            "a parameter",
            Member::Method(method("m", std::slice::from_ref(&function))),
        ),
        (
            "a method's bound",
            Member::Method(api::MethodOut {
                type_params: bounded.to_vec(),
                ..method("m", &[])
            }),
        ),
        (
            "a constructor's parameter",
            Member::Constructor(constructor(std::slice::from_ref(&function))),
        ),
        (
            "a class's bound",
            as_class(api::NestedClassOut {
                type_params: bounded.to_vec(),
                ..nested("N", Vec::new())
            }),
        ),
        (
            "a superclass",
            as_class(api::NestedClassOut {
                superclass: Some(function.clone()),
                ..nested("N", Vec::new())
            }),
        ),
        (
            "an interface",
            as_class(api::NestedClassOut {
                interfaces: vec![function.clone()],
                ..nested("N", Vec::new())
            }),
        ),
        (
            "a nested member",
            as_class(nested(
                "N",
                vec![Member::Field(field("f", function.clone()))],
            )),
        ),
    ] {
        assert_eq!(
            converted(member),
            Err("one: function_type output is unsupported".into()),
            "{place}"
        );
    }
}

#[test]
fn a_method_keeps_everything_its_plugin_writes() {
    let written = api::MethodOut {
        returns: ty("T"),
        type_params: vec![
            type_param("T", &[ty("Number"), generic("Comparable", &[ty("T")])]),
            type_param("U", &[]),
        ],
        annotations: vec![annotation("java.lang.Deprecated")],
        ..method("find", &[ty("U"), array(prim("int"))])
    };
    assert_eq!(
        converted(Member::Method(written)),
        Ok(
            "@java.lang.Deprecated public <T extends Number & Comparable<T>, U> \
             T find(U a0, int[] a1)"
                .into()
        )
    );
    for (flags, expected) in [
        ((false, false, false), Ok("public void m()")),
        ((true, false, false), Ok("public static void m()")),
        ((false, true, false), Ok("public final void m()")),
        ((true, true, false), Ok("public static final void m()")),
        ((false, false, true), Ok("public abstract void m()")),
        ((true, false, true), Err(())),
        ((false, true, true), Err(())),
    ] {
        let (is_static, is_final, is_abstract) = flags;
        assert_eq!(
            converted(Member::Method(api::MethodOut {
                is_static,
                is_final,
                is_abstract,
                ..method("m", &[])
            })),
            expected
                .map(String::from)
                .map_err(|()| "one: method `m` is abstract and also final or static".into()),
            "static, final and abstract: {flags:?}"
        );
    }
}

/// Java has four access levels, and `internal` is none of them.
#[test]
fn each_member_takes_javas_access_levels_and_refuses_internal() {
    use api::Access as A;
    type Build = fn(A) -> Member;
    let builders: [(&str, Build, &str); 4] = [
        (
            "method",
            |access| {
                Member::Method(api::MethodOut {
                    access,
                    ..method("m", &[])
                })
            },
            "void m()",
        ),
        (
            "constructor",
            |access| {
                Member::Constructor(api::ConstructorOut {
                    access,
                    ..constructor(&[])
                })
            },
            "new()",
        ),
        (
            "field",
            |access| {
                Member::Field(api::FieldOut {
                    access,
                    ..field("f", prim("int"))
                })
            },
            "int f",
        ),
        (
            "nested_class",
            |access| {
                Member::NestedClass(api::NestedClassOut {
                    access,
                    ..nested("N", Vec::new())
                })
            },
            "static class N",
        ),
    ];
    for (what, build, text) in builders {
        for (access, prefix) in [
            (A::Public, "public "),
            (A::Protected, "protected "),
            (A::Package, ""),
            (A::Private, "private "),
        ] {
            assert_eq!(converted(build(access)), Ok(format!("{prefix}{text}")));
        }
        assert_eq!(
            converted(build(A::Internal)),
            Err(format!(
                "one: {what} output with internal visibility is unsupported"
            ))
        );
    }
}

#[test]
fn a_kotlin_property_is_no_java_member() {
    let property = Member::Property(Box::new(api::PropertyOut {
        name: "p".into(),
        ty: prim("int"),
        receiver: None,
        access: api::Access::Public,
        modality: api::Modality::Final,
        modifiers: Vec::new(),
        annotations: Vec::new(),
        is_var: false,
    }));
    assert_eq!(
        converted(property),
        Err("one: property output is unsupported".into())
    );
}

#[test]
fn a_nested_class_keeps_its_header_and_refuses_what_its_kind_cannot_have() {
    use api::NestedKind as K;
    let plain = nested("N", Vec::new());
    let full = api::NestedClassOut {
        is_final: true,
        type_params: vec![type_param("T", &[ty("Number")])],
        superclass: Some(generic("Base", &[ty("T")])),
        interfaces: vec![ty("Runnable"), ty("a.B")],
        annotations: vec![annotation("p.Made")],
        ..plain.clone()
    };
    for (what, class, expected) in [
        (
            "everything a class can have",
            full,
            Ok("@p.Made public static final class N<T extends Number> \
                extends Base<T> implements Runnable, a.B"),
        ),
        (
            "an inner class",
            api::NestedClassOut {
                is_static: false,
                ..plain.clone()
            },
            Ok("public class N"),
        ),
        (
            "an abstract class",
            api::NestedClassOut {
                is_abstract: true,
                ..plain.clone()
            },
            Ok("public abstract static class N"),
        ),
        (
            "an interface",
            api::NestedClassOut {
                kind: K::Interface,
                interfaces: vec![ty("Runnable")],
                ..plain.clone()
            },
            Ok("public static interface N implements Runnable"),
        ),
        (
            "abstract and final",
            api::NestedClassOut {
                is_abstract: true,
                is_final: true,
                ..plain.clone()
            },
            Err("nested class `N` is abstract and final"),
        ),
        (
            "an interface with a superclass",
            api::NestedClassOut {
                kind: K::Interface,
                superclass: Some(ty("Base")),
                ..plain.clone()
            },
            Err("nested interface `N` can't have a superclass, `abstract` or `final`"),
        ),
        (
            "an abstract interface",
            api::NestedClassOut {
                kind: K::Interface,
                is_abstract: true,
                ..plain.clone()
            },
            Err("nested interface `N` can't have a superclass, `abstract` or `final`"),
        ),
        (
            "a final enum",
            api::NestedClassOut {
                kind: K::Enum,
                is_final: true,
                ..plain
            },
            Err("nested enum `N` can't have a superclass, `abstract` or `final`"),
        ),
    ] {
        assert_eq!(
            converted(Member::NestedClass(class)),
            expected
                .map(String::from)
                .map_err(|message| format!("one: {message}")),
            "{what}"
        );
    }
}

/// Every enum has `values()` and `valueOf(String)` (JLS 8.9.3).
#[test]
fn a_nested_enum_gains_the_methods_every_enum_has() {
    let level = api::NestedClassOut {
        kind: api::NestedKind::Enum,
        ..nested(
            "Level",
            vec![
                constant("LOW"),
                constant("HIGH"),
                Member::Method(method("rank", &[])),
            ],
        )
    };
    let run = plugins("@p.Gen class C {}", [members([Member::NestedClass(level)])]);
    assert_eq!(run.failures(), [""; 0]);
    assert_eq!(
        run.members("C.Level"),
        [
            "LOW",
            "HIGH",
            "public void rank()",
            "public static Level![] values()",
            "public static Level! valueOf(String! name)",
        ]
    );
    let bare = plugins(
        "@p.Gen class C {}",
        [members([Member::NestedClass(nested("Plain", Vec::new()))])],
    );
    assert_eq!(bare.members("C.Plain"), [""; 0]);
}

/// Only an enum has constants (JLS 8.9.1), so the class the constant goes
/// into decides, and not the class the plugin read.
#[test]
fn an_enum_constant_goes_only_into_an_enum() {
    let message = "one: enum constant `X` is added to a class that isn't an enum";
    let in_nested = |kind| {
        Member::NestedClass(api::NestedClassOut {
            kind,
            ..nested("N", vec![constant("X")])
        })
    };
    assert_eq!(
        converted_in("@p.Gen enum C { A }", constant("X")),
        Ok("X".into())
    );
    for (what, source, member) in [
        ("a class", "@p.Gen class C {}", constant("X")),
        ("an interface", "@p.Gen interface C {}", constant("X")),
        (
            "a class in an enum",
            "@p.Gen enum C { A }",
            in_nested(api::NestedKind::Class),
        ),
    ] {
        assert_eq!(converted_in(source, member), Err(message.into()), "{what}");
    }
    assert_eq!(
        converted_in("@p.Gen class C {}", in_nested(api::NestedKind::Enum)),
        Ok("public static enum N".into())
    );
}

/// The constant of a field is what Java analysis folds, at every depth, and
/// stands for the field's initializer.
#[test]
fn a_field_constant_reaches_java_analysis_with_its_own_type() {
    use api::FieldConstant as F;
    for (value, expected) in [
        (F::Boolean(true), Constant::Boolean(true)),
        (F::Byte(-1), Constant::Byte(-1)),
        (F::Short(300), Constant::Short(300)),
        (F::Char(0x41), Constant::Char(0x41)),
        (F::Int(-7), Constant::Int(-7)),
        (F::Long(1 << 40), Constant::Long(1 << 40)),
        (F::Float(1.5), Constant::Float(1.5)),
        (F::Double(2.5), Constant::Double(2.5)),
        (F::String("s".into()), Constant::String("s".into())),
    ] {
        let fielded = |name| {
            Member::Field(api::FieldOut {
                constant: Some(value.clone()),
                ..field(name, prim("int"))
            })
        };
        let inner = Member::NestedClass(nested("Inner", vec![fielded("INNER")]));
        let outer = Member::NestedClass(nested(
            "Outer",
            vec![Member::Field(field("plain", prim("int"))), inner],
        ));
        let run = plugins("@p.Gen class C {}", [members([fielded("TOP"), outer])]);
        let declarations = run.declarations();
        let top = ItemLoc::top_level(0);
        let outer = top.clone().nested(1);
        let constant_at = |class: &ItemLoc, index| {
            declarations
                .synthetic(class, index)
                .expect("a plugin's member")
                .constant
                .clone()
        };
        assert_eq!(constant_at(&top, 0), Some(expected.clone()));
        assert_eq!(constant_at(&top, 1), None);
        assert_eq!(constant_at(&outer, 0), None, "a field without a constant");
        assert_eq!(
            constant_at(&outer.nested(1), 0),
            Some(expected),
            "two classes deep"
        );
        let initialized = |class: &ClassItem, at: usize| matches!(&class.members[at], MemberItem::Field(f) if f.has_initializer);
        assert!(initialized(run.class("C"), 0));
        assert!(!initialized(run.class("C.Outer"), 0));
    }
}

/// The annotations of a method, a parameter, a constructor and a field keep
/// their elements, whose values an item tree holds as a source's.
#[test]
fn an_annotation_keeps_its_elements() {
    use api::AnnotationValue as V;
    let written = api::AnnotationDecl {
        name: "p.Made".into(),
        qualified_name: None,
        values: vec![
            ("value".into(), V::Str("text".into())),
            ("on".into(), V::Bool(false)),
            ("level".into(), V::EnumConstant("LOW".into())),
            ("type".into(), V::Class(ty("java.util.List"))),
            ("array".into(), V::Class(array(prim("int")))),
            (
                "all".into(),
                V::List(vec![V::Bool(true), V::Str("x".into())]),
            ),
            ("by".into(), V::Annotation(Box::new(annotation("Nested")))),
            ("number".into(), V::Other),
        ],
    };
    let shown = |annotations: &[Annotation]| -> Vec<String> {
        let [made] = annotations else {
            panic!("one annotation: {annotations:?}");
        };
        made.arguments
            .iter()
            .map(|arg| {
                let name = arg.name.as_ref().map_or("-", |name| name.as_str());
                let value = if let Some(text) = &arg.string_value {
                    format!("{text:?}")
                } else if let Some(value) = arg.boolean {
                    value.to_string()
                } else if let Some(constant) = &arg.enum_constant {
                    constant.to_string()
                } else if let Some(class) = &arg.class_literal {
                    let segments: Vec<_> = class.iter().map(|name| name.as_str()).collect();
                    format!("{}.class", segments.join("."))
                } else if let Some(elements) = &arg.elements {
                    format!("{} elements", elements.len())
                } else if let Some(annotation) = &arg.annotation {
                    format!("@{}", annotation.name)
                } else {
                    "unknown".into()
                };
                format!("{name} = {value}")
            })
            .collect()
    };
    let annotations = vec![written];
    let mut with_parameter = method("m", &[prim("int")]);
    with_parameter.params[0]
        .annotations
        .clone_from(&annotations);
    with_parameter.annotations.clone_from(&annotations);
    let run = plugins(
        "@p.Gen class C {}",
        [members([
            Member::Method(with_parameter),
            Member::Constructor(api::ConstructorOut {
                annotations: annotations.clone(),
                ..constructor(&[])
            }),
            Member::Field(api::FieldOut {
                annotations,
                ..field("f", prim("int"))
            }),
        ])],
    );
    let class = run.class("C");
    let [
        MemberItem::Method(made),
        MemberItem::Constructor(constructor),
        MemberItem::Field(field),
    ] = &class.members[..]
    else {
        panic!("three members");
    };
    for (place, annotations) in [
        ("a method", &made.annotations),
        ("a parameter", &made.params[0].annotations),
        ("a constructor", &constructor.annotations),
        ("a field", &field.annotations),
    ] {
        assert_eq!(
            shown(annotations),
            [
                // An element named `value` is one the source may leave out.
                "- = \"text\"",
                "on = false",
                "level = LOW",
                "type = java.util.List.class",
                "array = unknown",
                "all = 2 elements",
                "by = @Nested",
                "number = unknown",
            ],
            "{place}"
        );
    }
}

/// A plugin's member stands at the declaration that caused it: the class, a
/// field, or the record whose component it names. A member of a nested class
/// names the fields of the class the plugin read.
#[test]
fn a_member_stands_at_its_cause() {
    fn caused(cause: Option<&str>) -> [Member; 5] {
        let cause: Option<smol_str::SmolStr> = cause.map(Into::into);
        [
            Member::Method(api::MethodOut {
                cause: cause.clone(),
                ..method("m", &[])
            }),
            Member::Constructor(api::ConstructorOut {
                cause: cause.clone(),
                ..constructor(&[])
            }),
            Member::Field(api::FieldOut {
                cause: cause.clone(),
                ..field("g", prim("int"))
            }),
            Member::NestedClass(api::NestedClassOut {
                cause: cause.clone(),
                ..nested("N", Vec::new())
            }),
            Member::EnumConstant(api::EnumConstantOut {
                name: "X".into(),
                cause,
            }),
        ]
    }
    let source = "@p.Gen enum C { A; int f; void named() {} }";
    for member in caused(Some("f")) {
        let run = plugins(source, [members([member.clone()])]);
        let class = run.class("C");
        let MemberItem::Field(field) = &class.members[1] else {
            panic!("the field");
        };
        assert_eq!(
            run.declarations().synthetic_members()[0].cause,
            field.ast_id,
            "{member:?}"
        );
    }
    for member in caused(None) {
        let run = plugins(source, [members([member.clone()])]);
        assert_eq!(
            run.declarations().synthetic_members()[0].cause,
            run.class("C").ast_id,
            "{member:?}"
        );
    }
    // A method is no cause, nor is a name nothing declares.
    for name in ["named", "missing"] {
        for member in caused(Some(name)) {
            assert_eq!(
                converted_in(source, member),
                Err(format!("one: cause `{name}` names no field of the class"))
            );
        }
    }
    let record = plugins(
        "@p.Gen record C(int x) {}",
        [members([Member::Method(api::MethodOut {
            cause: Some("x".into()),
            ..method("withX", &[prim("int")])
        })])],
    );
    assert_eq!(
        record.declarations().synthetic_members()[0].cause,
        record.class("C").ast_id
    );
    let in_nested = Member::NestedClass(nested("N", caused(Some("f"))[..1].to_vec()));
    let run = plugins("@p.Gen class C { int f; }", [members([in_nested])]);
    assert_eq!(run.failures(), [""; 0]);
    let member = run
        .declarations()
        .synthetic(&ItemLoc::top_level(0).nested(1), 0)
        .expect("the nested method");
    let MemberItem::Field(field) = &run.class("C").members[0] else {
        panic!("the field");
    };
    assert_eq!(member.cause, field.ast_id);
}
