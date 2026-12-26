// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Identity: the name written resolves to the class it was written for.

use rowan::{TextRange, TextSize};
use vlie_salsa::{Db, DeclOrigin, FqName, TypeId};
use vlie_types::{IntegerConstant, Nullability, Type, TypeArg, TypeKind};

use super::{Case, java_case, kotlin_case, source, written};
use crate::formatting::FormatOptions;
use crate::refactor::types::{Scope, Slot, TypeWriter, Unrepresentable, import_edit, type_node};

/// Two classes `A` and `B` of package `p` that each declare a member `N`.
const TWO_MEMBERS: &[&str] = &[
    "package p; public interface A { class N {} }",
    "package p; public interface B { class N {} }",
    "package lib; public class N {}",
];

#[test]
fn a_member_two_supertypes_give_is_ambiguous() {
    let case = Case::java(
        &[TWO_MEMBERS[0], TWO_MEMBERS[1]],
        "package p; class C implements A, B { void f() { /*^*/ Object o = /*<*/new A.N()/*>*/; } }",
    );
    assert_eq!(case.write(Slot::Other), written("p.A.N"));
}

#[test]
fn a_local_class_is_not_its_namesake_in_a_sibling_block() {
    let case = Case::java(
        &[],
        "package p; class C { void f() { { class L {} Object o = /*<*/new L()/*>*/; } { class L {} /*^*/ } } }",
    );
    assert_eq!(case.write(Slot::Other), Err(Unrepresentable::OutOfScope));
}

#[test]
fn a_type_variable_of_a_local_class_method_is_that_methods_alone() {
    for owner in ["class L {", "Object l = new Object() {"] {
        let close = if owner.starts_with("class") {
            "}"
        } else {
            "};"
        };
        let main = format!(
            "package p; class C {{ void f() {{ {owner} <T> void g(T t) {{ /*^*/ Object o = /*<*/t/*>*/; }} {close} }} }}"
        );
        let case = Case::java(&[], &main);
        assert_eq!(case.write(Slot::Other), written("T"), "{main}");

        let main = format!(
            "package p; class C {{ void f() {{ {owner} <T> void g(T t) {{ Object o = /*<*/t/*>*/; }} <T> void h() {{ /*^*/ }} {close} }} }}"
        );
        let case = Case::java(&[], &main);
        assert_eq!(
            case.write(Slot::Other),
            Err(Unrepresentable::OutOfScope),
            "{main}"
        );
    }
}

/// A Java case typing two expressions: the first at the marks, the second
/// of the local `second`.
fn two_types(members: &str) -> (Case, [TextRange; 2]) {
    let main = format!(
        "package p; class C {{ {members} void f() {{ /*^*/ Object o = /*<*/lib.Source.get()/*>*/; Object s = lib.Other.get(); }} }}"
    );
    let case = Case::java(
        &[
            &source("java.util.List<java.lang.String>"),
            "package q; public class java {}",
            "package lib; public class Other { public static q.java get() { return null; } }",
        ],
        &main,
    );
    let ranges = ["lib.Source.get()", "lib.Other.get()"].map(|needle| {
        let start = main.find(needle).expect("expression");
        TextRange::at(
            TextSize::try_from(start).expect("offset"),
            TextSize::of(needle),
        )
    });
    (case, ranges)
}

#[test]
fn an_import_never_takes_over_the_package_of_a_qualified_name() {
    let (case, [list, java]) = two_types("class List {}");
    let db = case.db.db();
    let ty = |range| {
        crate::expression_types::expression_type(db, case.file, range).expect("an expression type")
    };
    let text = |node: crate::refactor::types::TypeSyntax| node.syntax().text().to_string();

    let mut writer = TypeWriter::new(db, case.file, case.at());
    let first = writer.write(ty(list), Slot::Other).map(text);
    assert_eq!(first, Ok("java.util.List<String>".to_owned()));
    let second = writer.write(ty(java), Slot::Other).map(text);
    assert_eq!(second, Ok("q.java".to_owned()));
    assert!(writer.imports().is_empty(), "{:?}", writer.imports());

    let mut writer = TypeWriter::new(db, case.file, case.at());
    let first = writer.write(ty(java), Slot::Other).map(text);
    assert_eq!(first, Ok("java".to_owned()));
    let second = writer.write(ty(list), Slot::Other).map(text);
    assert_eq!(second, Err(Unrepresentable::Shadowed));
    assert_eq!(writer.imports(), ["q.java"]);
}

#[test]
fn java_protected_and_private_members_are_checked_from_the_place() {
    let base = "package lib; public class Base { protected static class P {} public static P get() { return null; } }";
    let body = "void f() { /*^*/ Object o = /*<*/lib.Base.get()/*>*/; }";

    let case = Case::java(&[base], &format!("package p; class C {{ {body} }}"));
    assert_eq!(case.write(Slot::Other), Err(Unrepresentable::Inaccessible));

    // A subclass names it, but its import stands outside the class.
    let case = Case::java(
        &[base],
        &format!("package p; class C extends lib.Base {{ {body} }}"),
    );
    assert_eq!(case.write(Slot::Other), written("P"));
    let case = Case::java(
        &[base],
        &format!("package p; class C {{ void g() {{ new lib.Base() {{ {body} }}; }} }}"),
    );
    // An anonymous class's inherited members are not told apart, so the
    // qualified name is written, which its body may use.
    assert_eq!(case.write(Slot::Other), written("lib.Base.P"));

    let case = Case::java(
        &[],
        "package p; class Other { private static class S {} static S get() { return null; } } class C { void f() { /*^*/ Object o = /*<*/Other.get()/*>*/; } }",
    );
    assert_eq!(case.write(Slot::Other), Err(Unrepresentable::Inaccessible));

    let case = Case::java(
        &[],
        "package p; class C { static class Inner { private static class S {} static S get() { return null; } } void f() { /*^*/ Object o = /*<*/Inner.get()/*>*/; } }",
    );
    assert_eq!(case.write(Slot::Other), written("p.C.Inner.S"));
}

/// `List<List<...String>>`, deeper than any walk by recursion survives.
fn deep_type<'db>(case: &'db Case) -> vlie_types::Type<'db> {
    let db = case.db.db();
    let list = vlie_def::resolve_type_id(db, "java.util", "List").expect("List");
    let mut ty = case.ty();
    for _ in 0..20_000 {
        ty = applied(db, list, vec![TypeArg::Invariant(ty)]);
    }
    ty
}

fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: Vec<TypeArg<'db>>) -> Type<'db> {
    let args = args.into();
    let kind = TypeKind::Applied {
        base,
        args,
        outer: None,
    };
    Type::new(db, kind, Nullability::NotNull)
}

#[test]
fn a_type_nested_past_the_depth_bound_is_refused() {
    let java = java_case("java.lang.String", "", "");
    let kotlin = kotlin_case("String", "");
    for case in [&java, &kotlin] {
        let mut writer = TypeWriter::new(case.db.db(), case.file, case.at());
        assert_eq!(
            writer.write(deep_type(case), Slot::Other).map(|_| ()),
            Err(Unrepresentable::NotDenotable)
        );
    }
    let mut java = java;
    java.set_java_release(17);
    let mut writer = TypeWriter::new(java.db.db(), java.file, java.at());
    assert!(writer.write(deep_type(&java), Slot::Local).is_ok());
}

#[test]
fn java_var_checks_the_whole_type() {
    let mut case = java_case("java.lang.String", "", "");
    case.set_java_release(17);
    let db = case.db.db();
    let string = case.ty();
    let missing = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("lib", &["Missing"]),
    );
    let unresolved = applied(db, missing, Vec::new());
    let list = vlie_def::resolve_type_id(db, "java.util", "List").expect("List");
    let intersection = Type::new(
        db,
        TypeKind::Intersection(Box::new([string, applied(db, list, Vec::new())])),
        Nullability::NotNull,
    );
    let flexible = |upper| {
        Type::new(
            db,
            TypeKind::Flexible {
                lower: string,
                upper,
            },
            Nullability::Unknown,
        )
    };
    let alias = |expansion| {
        Type::new(
            db,
            TypeKind::Alias {
                alias_id: list,
                expansion,
            },
            Nullability::NotNull,
        )
    };
    let constant = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(1),
            unsigned: false,
        }),
        Nullability::NotNull,
    );
    let in_list = |ty| applied(db, list, vec![TypeArg::Invariant(ty)]);
    for (ty, refusal) in [
        (unresolved, Unrepresentable::NotDenotable),
        (in_list(unresolved), Unrepresentable::NotDenotable),
        (constant, Unrepresentable::NotDenotable),
        (flexible(intersection), Unrepresentable::Intersection),
        (in_list(alias(intersection)), Unrepresentable::Intersection),
    ] {
        let mut writer = TypeWriter::new(db, case.file, case.at());
        assert_eq!(
            writer.write(ty, Slot::Local).map(|_| ()),
            Err(refusal),
            "{ty:?}"
        );
    }
}

/// The classes `ty` names, each with those of its arguments.
fn shape(db: &dyn Db, ty: Type<'_>) -> String {
    match ty.kind(db) {
        TypeKind::Applied { base, args, .. } => {
            let fqn = base.fqn_ref(db);
            let args: Vec<_> = args
                .iter()
                .filter_map(TypeArg::inner)
                .map(|arg| shape(db, arg))
                .collect();
            format!("{}.{}{args:?}", fqn.package, fqn.class_path.join("."))
        }
        TypeKind::Flexible { lower, .. } => shape(db, *lower),
        other => format!("{other:?}"),
    }
}

/// Splices the written type and its imports into the file, and reads what a
/// local declared with it resolves to there.
fn assert_resolves_back(others: &[&str], main: &str) {
    let case = Case::java(others, main);
    let db = case.db.db();
    let scope = Scope {
        at: case.at(),
        slot: Slot::Other,
    };
    let node = type_node(db, case.file, scope, case.ty()).expect("a type node");
    let probe = format!(
        "{} probe = null; Object used = probe; ",
        node.syntax.syntax().text()
    );
    let mut text = main.to_owned();
    text.insert_str(usize::from(case.at()), &probe);
    if let Some((range, insert)) =
        import_edit(db, case.file, &node.imports, &FormatOptions::default())
    {
        text.replace_range(std::ops::Range::<usize>::from(range), &insert);
    }

    let edited = Case::java(others, &text);
    let start = text.find("used = probe").expect("probe") + "used = ".len();
    let range = TextRange::at(
        TextSize::try_from(start).expect("offset"),
        TextSize::of("probe"),
    );
    let db2 = edited.db.db();
    let found = crate::expression_types::expression_type(db2, edited.file, range)
        .expect("the probe's type");
    assert_eq!(shape(db2, found), shape(db, case.ty()), "{text}");
}

#[test]
fn written_java_types_resolve_back_to_the_same_classes() {
    let result = "java.util.Map<java.util.List<java.lang.String>, java.awt.List>";
    for header in ["", "import java.util.*;", "import java.awt.List;"] {
        for members in ["", "class Map {}", "class String {}"] {
            let main = format!(
                "package p;\n{header}\nclass C {{ {members} void f() {{ /*^*/ Object o = /*<*/lib.Source.get()/*>*/; }} }}"
            );
            assert_resolves_back(&[&source(result)], &main);
        }
    }
    assert_resolves_back(
        TWO_MEMBERS,
        "package p; class C implements A, B { void f() { /*^*/ Object o = /*<*/new A.N()/*>*/; } }",
    );
}

#[test]
fn written_kotlin_types_resolve_back_to_the_same_classes() {
    let library = "package lib\nclass Box<T>\nfun get(): Box<String> = TODO()";
    for header in [
        "",
        "class Box",
        "import other.Box",
        "class String",
        "class lib",
    ] {
        let main = format!(
            "package p\nimport lib.get\n{header}\nfun f() {{ /*^*/ val x = /*<*/get()/*>*/ }}"
        );
        // A local's annotation needs the builtin declared to resolve.
        let builtin = "package kotlin\nclass String";
        let case = Case::kotlin(&[], &[builtin, library], &main);
        let db = case.db.db();
        let scope = Scope {
            at: case.at(),
            slot: Slot::Other,
        };
        // `class lib` obscures the package, so only an import can name `Box`.
        let node = type_node(db, case.file, scope, case.ty()).expect("a type node");
        let mut text = main;
        let probe = format!(
            "val probe: {} = TODO()\n val used = probe\n ",
            node.syntax.syntax().text()
        );
        text.insert_str(usize::from(case.at()), &probe);
        if let Some((range, insert)) =
            import_edit(db, case.file, &node.imports, &FormatOptions::default())
        {
            text.replace_range(std::ops::Range::<usize>::from(range), &insert);
        }

        let edited = Case::kotlin(&[], &[builtin, library], &text);
        let start = text.find("used = probe").expect("probe") + "used = ".len();
        let range = TextRange::at(
            TextSize::try_from(start).expect("offset"),
            TextSize::of("probe"),
        );
        let db2 = edited.db.db();
        let found = crate::expression_types::expression_type(db2, edited.file, range)
            .expect("the probe's type");
        assert_eq!(shape(db2, found), shape(db, case.ty()), "{text}");
    }
}
