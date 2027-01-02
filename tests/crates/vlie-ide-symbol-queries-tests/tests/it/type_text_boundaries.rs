// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ide_symbol_queries::type_text::{
    TypeArgument, TypeArguments, formatted_type, instantiated_text, receiver_text,
    source_type_text, type_ref_text,
};
use vlie_item_tree::{Name, PrimitiveType, TypeRef, WildcardBound};
use vlie_type_model::Nullability;

fn named(name: &str, nullability: Nullability) -> TypeRef {
    TypeRef::Named {
        qualifier: Box::default(),
        name: Name::new(name),
        type_args: Box::default(),
        qualifier_args: Box::default(),
        nullable: nullability,
    }
}

fn function(nullable: Nullability) -> TypeRef {
    TypeRef::Function {
        context: Box::default(),
        receiver: None,
        params: Box::from([TypeRef::Primitive(PrimitiveType::Int)]),
        ret: Box::new(named("Result", Nullability::Nullable)),
        suspend: false,
        nullable,
    }
}

#[test]
fn arrays_wildcards_and_platform_types_respect_the_display_language() {
    let primitive = TypeRef::Primitive(PrimitiveType::Int);
    let array = TypeRef::Array {
        element: Box::new(primitive.clone()),
        nullable: Nullability::Nullable,
    };
    assert_eq!(type_ref_text(&array, false), "int[]");
    assert_eq!(type_ref_text(&array, true), "IntArray?");
    let unknown = named("Value", Nullability::Unknown);
    let objects = TypeRef::Array {
        element: Box::new(unknown),
        nullable: Nullability::Unknown,
    };
    assert_eq!(type_ref_text(&objects, true), "Array<Value!>!");
    assert_eq!(source_type_text(&objects, true), "Array<Value>");
    for (bound, java, kotlin) in [
        (None, "?", "*"),
        (
            Some((WildcardBound::Extends, Box::new(primitive.clone()))),
            "? extends int",
            "out Int",
        ),
        (
            Some((WildcardBound::Super, Box::new(primitive))),
            "? super int",
            "in Int",
        ),
    ] {
        let ty = TypeRef::Wildcard { bound };
        assert_eq!(type_ref_text(&ty, false), java);
        assert_eq!(type_ref_text(&ty, true), kotlin);
    }
    assert_eq!(type_ref_text(&TypeRef::Error, true), "?");
}

#[test]
fn nullable_function_types_and_receivers_are_parenthesized_only_when_needed() {
    let nonnull = function(Nullability::NotNull);
    let nullable = function(Nullability::Nullable);
    assert_eq!(type_ref_text(&nonnull, true), "(Int) -> Result?");
    assert_eq!(type_ref_text(&nullable, true), "((Int) -> Result?)?");
    assert_eq!(
        receiver_text(&nonnull, &type_ref_text(&nonnull, true)),
        "((Int) -> Result?)."
    );
    assert_eq!(
        receiver_text(&nullable, &type_ref_text(&nullable, true)),
        "((Int) -> Result?)?."
    );
    let args = TypeArguments::from_iter([("T".into(), TypeArgument::written(&nonnull, true))]);
    assert_eq!(
        instantiated_text(&named("T", Nullability::Nullable), true, &args),
        "((Int) -> Result?)?"
    );
    assert_eq!(
        instantiated_text(&named("T", Nullability::NotNull), true, &args),
        "(Int) -> Result?"
    );
    let already_nullable =
        TypeArguments::from_iter([("T".into(), TypeArgument::written(&nullable, true))]);
    assert_eq!(
        instantiated_text(&named("T", Nullability::Nullable), true, &already_nullable),
        "((Int) -> Result?)?"
    );
}

#[test]
fn function_type_rendering_preserves_context_parameters() {
    let ty = TypeRef::Function {
        context: Box::from([
            named("Context", Nullability::NotNull),
            named("Other", Nullability::NotNull),
        ]),
        receiver: Some(Box::new(named("Receiver", Nullability::NotNull))),
        params: Box::default(),
        ret: Box::new(named("Result", Nullability::NotNull)),
        suspend: true,
        nullable: Nullability::NotNull,
    };
    assert_eq!(
        source_type_text(&ty, true),
        "suspend context(Context, Other) Receiver.() -> Result"
    );
}

#[test]
fn generated_type_text_qualifies_and_quotes_non_imported_names() {
    let qualified = TypeRef::Named {
        qualifier: Box::from([Name::new("foreign"), Name::new("is")]),
        name: Name::new("class"),
        type_args: Box::from([named("T", Nullability::NotNull)]),
        qualifier_args: Box::default(),
        nullable: Nullability::Unknown,
    };
    assert_eq!(
        formatted_type(
            &qualified,
            true,
            &TypeArguments::default(),
            Some("here"),
            false
        ),
        "foreign.`is`.`class`<T>"
    );
    assert_eq!(
        formatted_type(
            &qualified,
            false,
            &TypeArguments::default(),
            Some("here"),
            false
        ),
        "foreign.is.class<T>"
    );
}

#[test]
fn generated_document_error_types_use_parseable_fallbacks() {
    let error = TypeRef::Error;
    let array = TypeRef::Array {
        element: Box::new(TypeRef::Error),
        nullable: Nullability::NotNull,
    };
    let generic = TypeRef::Named {
        qualifier: Box::from([Name::new("p")]),
        name: Name::new("Box"),
        type_args: Box::from([TypeRef::Error]),
        qualifier_args: Box::default(),
        nullable: Nullability::NotNull,
    };
    for (ty, java, kotlin) in [
        (error, "Object", "Any"),
        (array, "Object[]", "Array<Any>"),
        (generic, "p.Box<Object>", "p.Box<Any>"),
    ] {
        assert_eq!(
            formatted_type(&ty, false, &TypeArguments::default(), Some(""), false),
            java
        );
        assert_eq!(
            formatted_type(&ty, true, &TypeArguments::default(), Some(""), false),
            kotlin
        );
    }
    assert_eq!(type_ref_text(&TypeRef::Error, false), "?");
    assert_eq!(type_ref_text(&TypeRef::Error, true), "?");
}

#[test]
fn member_class_queries_follow_type_parameter_bounds_and_platform_lower_types() {
    use rowan::TextSize;
    use vlie_hir_queries::DefKind;
    use vlie_ide_symbol_queries::navigation::symbol_view;
    use vlie_ide_symbol_queries::type_text::{declared_type, member_classes};
    use vlie_test_mocks::TestDb;
    use vlie_type_model::{Type, TypeArg, TypeKind};

    let text = "interface Left {} interface Right {} class Container<T extends Left & Right,U> {}";
    let (mut fixture, file) = TestDb::single_java(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let view = symbol_view(db, file);
    let class = |name| {
        let at = TextSize::of(&text[..text.find(name).unwrap()]);
        let DefKind::Type(id) = vlie_ide_symbol_queries::symbol_at(db, file, at).unwrap() else {
            panic!("expected a class {name}");
        };
        id
    };
    let left = class("Left");
    let right = class("Right");
    let container = class("Container");
    let ty = declared_type(db, view, container);
    let TypeKind::Applied { base, args, outer } = ty.kind(db) else {
        panic!("expected parameterized class");
    };
    assert_eq!(*base, container);
    assert!(outer.is_none());
    assert_eq!(args.len(), 2);
    let [TypeArg::Invariant(bounded), TypeArg::Invariant(unbounded)] = args.as_ref() else {
        panic!("expected invariant type parameters");
    };
    for (index, ty) in [(0, *bounded), (1, *unbounded)] {
        assert_eq!(
            ty.kind(db),
            &TypeKind::TypeParam {
                owner: container,
                index
            }
        );
    }
    let classes = member_classes(db, view, *bounded);
    assert_eq!(classes, [left, right]);
    let any = member_classes(db, view, *unbounded);
    assert_eq!(any.len(), 1);
    assert_eq!(any[0].fqn(db).display(), "kotlin.Any");
    let lower = Type::new(
        db,
        TypeKind::Applied {
            base: container,
            args: args.clone(),
            outer: None,
        },
        Nullability::NotNull,
    );
    let upper = Type::new(
        db,
        TypeKind::Applied {
            base: container,
            args: args.clone(),
            outer: None,
        },
        Nullability::Nullable,
    );
    let platform = Type::new(
        db,
        TypeKind::Flexible { lower, upper },
        Nullability::Unknown,
    );
    assert_eq!(member_classes(db, view, platform), [container]);
    let joined = Type::new(
        db,
        TypeKind::Intersection(Box::new([platform, *bounded])),
        Nullability::NotNull,
    );
    assert_eq!(member_classes(db, view, joined), [container, left, right]);
    assert!(member_classes(db, view, Type::new_error(db)).is_empty());
}

#[test]
fn member_class_queries_name_kotlin_builtin_carriers_without_a_classpath() {
    use vlie_declaration_index::ClassViewKey;
    use vlie_ide_symbol_queries::type_text::member_classes;
    use vlie_test_mocks::TestDb;
    use vlie_type_model::{IntegerConstant, PrimitiveType as ModelPrimitive, Type, TypeKind};

    let fixture = TestDb::new();
    let db = fixture.db();
    let view = ClassViewKey::POOL;
    let primitive = Type::new_primitive(db, ModelPrimitive::Int);
    let int_constant = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(1),
            unsigned: false,
        }),
        Nullability::NotNull,
    );
    let uint_constant = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(1),
            unsigned: true,
        }),
        Nullability::NotNull,
    );
    let unit = Type::new_unit(db);
    let function = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([primitive]),
            ret: unit,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let array = Type::new(db, TypeKind::Array(unit), Nullability::NotNull);
    for (ty, expected) in [
        (primitive, "Int"),
        (int_constant, "Int"),
        (uint_constant, "UInt"),
        (unit, "Unit"),
        (function, "Any"),
        (array, "Array"),
    ] {
        let classes = member_classes(db, view, ty);
        assert_eq!(classes.len(), 1, "{expected}");
        assert_eq!(classes[0].fqn(db).class_path.as_ref(), [expected]);
    }
}

#[test]
fn captured_member_classes_follow_upper_bounds_and_deduplicate_repeated_classes() {
    use rowan::TextSize;
    use vlie_hir_queries::DefKind;
    use vlie_ide_symbol_queries::navigation::symbol_view;
    use vlie_ide_symbol_queries::type_text::{declared_type, member_classes};
    use vlie_test_mocks::TestDb;
    use vlie_type_model::{CaptureBounds, CaptureSite, Type, TypeKind};

    let text = "interface Left {} interface Right {} class Owner<T,U> {}";
    let (mut fixture, file) = TestDb::single_java(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let view = symbol_view(db, file);
    let id = |name| {
        let offset = TextSize::of(&text[..text.find(name).unwrap()]);
        let DefKind::Type(id) = vlie_ide_symbol_queries::symbol_at(db, file, offset).unwrap()
        else {
            panic!("expected class {name}");
        };
        id
    };
    let (left, right, owner) = (id("Left"), id("Right"), id("Owner"));
    let upper = Type::new(
        db,
        TypeKind::Intersection(Box::new([
            declared_type(db, view, left),
            declared_type(db, view, right),
            declared_type(db, view, left),
        ])),
        Nullability::NotNull,
    );
    let captured = Type::capture_group(
        db,
        owner,
        CaptureSite::Receiver,
        &[
            CaptureBounds {
                index: 0,
                upper,
                lower: None,
            },
            CaptureBounds {
                index: 1,
                upper: Type::capture_self_placeholder(db, owner, 0),
                lower: Some(declared_type(db, view, right)),
            },
        ],
        Nullability::NotNull,
    );
    for ty in captured {
        assert_eq!(member_classes(db, view, ty), [left, right]);
    }
}

#[test]
fn deep_declared_bounds_and_cycles_finish_with_all_reachable_classes() {
    use rowan::TextSize;
    use vlie_hir_queries::DefKind;
    use vlie_ide_symbol_queries::navigation::symbol_view;
    use vlie_ide_symbol_queries::type_text::member_classes;
    use vlie_test_mocks::TestDb;
    use vlie_type_model::{Type, TypeKind};

    let mut bounds = (0..40)
        .map(|i| format!("T{i} extends T{}", i + 1))
        .collect::<Vec<_>>();
    bounds.push("T40 extends Leaf".into());
    bounds.push("A extends B".into());
    bounds.push("B extends A".into());
    let text = format!(
        "interface Leaf {{}} class Container<{}> {{}}",
        bounds.join(", ")
    );
    let (mut fixture, file) = TestDb::single_java(&text);
    fixture.seal_workspace();
    let db = fixture.db();
    let view = symbol_view(db, file);
    let id = |name| {
        let offset = TextSize::of(&text[..text.find(name).unwrap()]);
        let DefKind::Type(id) = vlie_ide_symbol_queries::symbol_at(db, file, offset).unwrap()
        else {
            panic!("expected class {name}");
        };
        id
    };
    let owner = id("Container");
    let parameter = |index| {
        Type::new(
            db,
            TypeKind::TypeParam { owner, index },
            Nullability::NotNull,
        )
    };
    assert_eq!(member_classes(db, view, parameter(0)), [id("Leaf")]);
    assert!(member_classes(db, view, parameter(41)).is_empty());
    assert!(member_classes(db, view, parameter(42)).is_empty());
}
