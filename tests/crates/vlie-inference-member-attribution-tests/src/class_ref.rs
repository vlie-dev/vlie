// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{class, context};
use crate::java_accessor_candidates::accessor;
use vlie_inference_member_attribution::class_ref::*;
use vlie_inference_member_attribution::java_accessor_candidates::JavaPropertyAccessorOps;
use vlie_salsa::{Db, WellKnownType};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

fn known_type<'db>(
    db: &'db dyn Db,
    known: WellKnownType,
    arg: TypeArg<'db>,
    nullability: Nullability,
) -> Type<'db> {
    let base = vlie_declaration_index::resolve_type_id(db, known.package(), known.simple_name())
        .expect("class fixture");
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([arg]),
            outer: None,
        },
        nullability,
    )
}

#[test]
fn java_cannot_use_kotlin_class_conversion_property() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin.reflect\ninterface KClass<T : Any>");
    fixture.add_java("package java.lang; public class Class<T> {}");
    let (file, _) = fixture.add_java("class C { void f() {} }");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let c = crate::fixtures::applied(ctx.db, class(ctx.db, "C"), vec![]);
    let reference = InferTy::Resolved(known_type(
        ctx.db,
        WellKnownType::KotlinKClass,
        TypeArg::Invariant(c),
        Nullability::NotNull,
    ));
    assert!(java_class_of_kclass(&ctx, &reference, "java").is_none());
}

#[test]
fn class_conversion_preserves_variance_and_normalizes_inner_nullness() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin.reflect\ninterface KClass<T : Any>");
    fixture.add_java("package java.lang; public class Class<T> {}");
    let (file, _) = fixture.add_kotlin("class Box\nfun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let box_id = class(ctx.db, "Box");
    for nullability in [
        Nullability::Nullable,
        Nullability::Unknown,
        Nullability::NotNull,
    ] {
        let ty = Type::new(
            ctx.db,
            TypeKind::Applied {
                base: box_id,
                args: Box::default(),
                outer: None,
            },
            nullability,
        );
        let kclass = InferTy::Resolved(known_type(
            ctx.db,
            WellKnownType::KotlinKClass,
            TypeArg::Covariant(ty),
            Nullability::NotNull,
        ));
        for (name, expected_nullability) in [
            ("java", Nullability::NotNull),
            ("javaObjectType", Nullability::NotNull),
            ("javaPrimitiveType", Nullability::Nullable),
        ] {
            let InferTy::Resolved(result) =
                java_class_of_kclass(&ctx, &kclass, name).expect("class conversion")
            else {
                panic!("expected a class");
            };
            assert_eq!(result.nullability(ctx.db), expected_nullability);
            let TypeKind::Applied { base, args, .. } = result.kind(ctx.db) else {
                panic!("expected applied Class");
            };
            assert!(base.is(ctx.db, WellKnownType::JavaLangClass));
            assert!(
                matches!(args.as_ref(), [TypeArg::Covariant(inner)] if inner.nullability(ctx.db) == Nullability::NotNull)
            );
        }
        assert!(java_class_of_kclass(&ctx, &kclass, "name").is_none());
        assert!(java_class_of_kclass(&ctx, &InferTy::Resolved(ty), "java").is_none());
    }
}

#[test]
fn annotation_class_values_are_exposed_as_kclass() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin.reflect\ninterface KClass<T : Any>");
    fixture.add_java("package java.lang; public class Class<T> {}");
    fixture.add_java("@interface Marker { Class<?> value(); }");
    let (file, _) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let java_class = known_type(
        ctx.db,
        WellKnownType::JavaLangClass,
        TypeArg::Star,
        Nullability::Nullable,
    );
    let getter = accessor(class(ctx.db, "Marker"), java_class, None);
    let result = getter.result(&ctx);
    assert_eq!(result.nullability(ctx.db), Nullability::NotNull);
    assert!(
        matches!(result.kind(ctx.db), TypeKind::Applied {base,args,..} if base.is(ctx.db, WellKnownType::KotlinKClass) && args.as_ref() == [TypeArg::Star])
    );
}

#[test]
fn class_literal_uses_invariant_classifier_and_covariant_value_type() {
    use vlie_hir_queries::{ClassRefTarget, Expr};
    use vlie_item_tree::{Name, TypeRef};

    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin.reflect\ninterface KClass<T : Any>");
    fixture.add_java("package java.lang; public class Class<T> {}");
    let (file, _) = fixture.add_kotlin("class A\nfun f(x: A) { A::class; x::class }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 1, 0);
    let a = class(ctx.db, "A");
    let ty = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: a,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let refs: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::ClassRef(ClassRefTarget::Expr(of)) => Some((id, *of)),
            _ => None,
        })
        .collect();
    assert_eq!(refs.len(), 2);
    infer_class_ref_type(&mut ctx, refs[0].0, &TypeRef::named([], Name::new("A")));
    let InferTy::Resolved(class_ty) = ctx.expr_ty(refs[0].0) else {
        panic!("named class");
    };
    assert!(
        matches!(class_ty.kind(ctx.db), TypeKind::Applied {args,..} if matches!(args.as_ref(), [TypeArg::Invariant(inner)] if *inner == ty))
    );
    ctx.in_progress
        .record_expr(refs[1].1, InferTy::Resolved(ty));
    infer_class_ref_expr(&mut ctx, refs[1].0, refs[1].1);
    let InferTy::Resolved(value_ty) = ctx.expr_ty(refs[1].0) else {
        panic!("value class");
    };
    assert!(
        matches!(value_ty.kind(ctx.db), TypeKind::Applied {args,..} if matches!(args.as_ref(), [TypeArg::Covariant(inner)] if *inner == ty))
    );
}

#[test]
fn class_conversion_preserves_every_projection_and_rejects_bad_receiver_shapes() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin.reflect\ninterface KClass<T : Any>");
    fixture.add_java("package java.lang; public class Class<T> {}");
    let (file, _) = fixture.add_kotlin("class Value\nfun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let ty = crate::fixtures::applied(ctx.db, class(ctx.db, "Value"), vec![]);
    for arg in [
        TypeArg::Invariant(ty),
        TypeArg::Covariant(ty),
        TypeArg::Contravariant(ty),
        TypeArg::Star,
    ] {
        let reference = InferTy::Resolved(known_type(
            ctx.db,
            WellKnownType::KotlinKClass,
            arg.clone(),
            Nullability::NotNull,
        ));
        let InferTy::Resolved(result) = java_class_of_kclass(&ctx, &reference, "java").unwrap()
        else {
            panic!("Class type");
        };
        assert!(matches!(result.kind(ctx.db),TypeKind::Applied{args,..} if args.as_ref()==[arg]));
    }
    let base = vlie_declaration_index::resolve_type_id(ctx.db, "kotlin.reflect", "KClass").unwrap();
    for args in [vec![], vec![TypeArg::Star, TypeArg::Star]] {
        let wrong = InferTy::Resolved(crate::fixtures::applied(ctx.db, base, args));
        assert!(java_class_of_kclass(&ctx, &wrong, "java").is_none());
    }
    assert!(java_class_of_kclass(&ctx, &InferTy::IntLiteral, "java").is_none());
    assert!(
        java_class_of_kclass(&ctx, &InferTy::Resolved(Type::new_unit(ctx.db)), "java").is_none()
    );
}

#[test]
fn class_literal_qualified_classifier_and_unknown_named_target() {
    use vlie_hir_queries::{ClassRefTarget, Expr};
    use vlie_item_tree::{Name, TypeRef};
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin.reflect\ninterface KClass<T : Any>");
    let (file, _) = fixture
        .add_kotlin("class Outer { class Inner }\nfun f() { Outer.Inner::class; Missing::class }");
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 1, 0);
    let refs: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::ClassRef(ClassRefTarget::Expr(of)) => Some((id, *of)),
            _ => None,
        })
        .collect();
    assert_eq!(refs.len(), 2);
    infer_class_ref_expr(&mut ctx, refs[0].0, refs[0].1);
    assert!(
        matches!(ctx.expr_ty(refs[0].0),InferTy::Resolved(t) if matches!(t.kind(ctx.db),TypeKind::Applied{args,..} if matches!(args.as_ref(),[TypeArg::Invariant(inner)] if matches!(inner.kind(ctx.db),TypeKind::Applied{base,..} if base.fqn(ctx.db).class_path.last().is_some_and(|name|name=="Inner")))))
    );
    infer_class_ref_type(
        &mut ctx,
        refs[1].0,
        &TypeRef::named([], Name::new("Missing")),
    );
    assert!(matches!(ctx.expr_ty(refs[1].0),InferTy::Resolved(t) if t.has_error(ctx.db)));
}

#[test]
fn annotation_class_array_becomes_kotlin_array_of_kclass() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin.reflect\ninterface KClass<T : Any>");
    fixture.add_java("package java.lang; public class Class<T> {}");
    fixture.add_java("@interface Marker { Class<?> value(); }");
    let (file, _) = fixture.add_kotlin("fun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let class_value = known_type(
        ctx.db,
        WellKnownType::JavaLangClass,
        TypeArg::Star,
        Nullability::Unknown,
    );
    let array = Type::new(ctx.db, TypeKind::Array(class_value), Nullability::Nullable);
    let exposed = accessor(class(ctx.db, "Marker"), array, None).result(&ctx);
    let TypeKind::Applied { base, args, .. } = exposed.kind(ctx.db) else {
        panic!("Kotlin array");
    };
    assert!(base.is(ctx.db, WellKnownType::KotlinArray));
    assert!(
        matches!(args.as_ref(),[TypeArg::Invariant(t)] if matches!(t.kind(ctx.db),TypeKind::Applied{base,args,..} if base.is(ctx.db,WellKnownType::KotlinKClass)&&args.as_ref()==[TypeArg::Star]))
    );
    assert_eq!(exposed.nullability(ctx.db), Nullability::NotNull);
}

#[test]
fn lexical_type_parameter_class_literal_and_definitely_non_null_java_projection() {
    use vlie_hir_queries::{ClassRefTarget, Expr};
    use vlie_name_resolution::ResolvedName;
    let mut fixture = TestDb::new();
    fixture.add_kotlin("package kotlin.reflect\ninterface KClass<T : Any>");
    fixture.add_kotlin("package kotlin\nopen class Any");
    fixture.add_java("package java.lang; public class Class<T> {} ");
    let (file, _) = fixture.add_kotlin(
        "class Value\ninline fun <reified T> f() { T::class; val T = Value(); T::class }",
    );
    fixture.seal_workspace();
    let mut ctx = context(fixture.db(), file, 1, 0);
    let db = ctx.db;
    let mut refs: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::ClassRef(ClassRefTarget::Expr(of)) => Some((id, *of)),
            _ => None,
        })
        .collect();
    refs.sort_by_key(|(id, _)| ctx.expr_position(*id));
    assert_eq!(refs.len(), 2);
    infer_class_ref_expr(&mut ctx, refs[0].0, refs[0].1);
    let InferTy::Resolved(kclass) = ctx.expr_ty(refs[0].0) else {
        panic!("KClass")
    };
    let TypeKind::Applied { args, .. } = kclass.kind(db) else {
        panic!("applied KClass")
    };
    let [TypeArg::Invariant(tp)] = args.as_ref() else {
        panic!("invariant classifier")
    };
    let param = match tp.kind(db) {
        TypeKind::TypeParam { .. } => *tp,
        TypeKind::Intersection(parts) => *parts
            .iter()
            .find(|t| matches!(t.kind(db), TypeKind::TypeParam { .. }))
            .expect("lexical type parameter in definitely-non-null type"),
        other => panic!("lexical type parameter: {other:?}"),
    };
    let value = crate::fixtures::applied(db, class(db, "Value"), vec![]);
    let binding = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find(|(_, b)| b.name.as_str() == "T")
        .unwrap()
        .0;
    ctx.in_progress
        .path_resolutions
        .insert(refs[1].1, ResolvedName::Local(binding));
    ctx.in_progress
        .record_expr(refs[1].1, InferTy::Resolved(value));
    infer_class_ref_expr(&mut ctx, refs[1].0, refs[1].1);
    assert!(
        matches!(ctx.expr_ty(refs[1].0),InferTy::Resolved(t) if matches!(t.kind(db),TypeKind::Applied{args,..} if matches!(args.as_ref(),[TypeArg::Covariant(inner)] if *inner==value)))
    );
    let any = vlie_declaration_index::resolve_type_id(db, "kotlin", "Any").unwrap();
    let any = crate::fixtures::applied(db, any, vec![]);
    let nonnull = Type::new(
        db,
        TypeKind::Intersection(Box::new([param, any])),
        Nullability::NotNull,
    );
    let kclass = known_type(
        db,
        WellKnownType::KotlinKClass,
        TypeArg::Invariant(nonnull),
        Nullability::NotNull,
    );
    let InferTy::Resolved(java) =
        java_class_of_kclass(&ctx, &InferTy::Resolved(kclass), "java").unwrap()
    else {
        panic!("Class")
    };
    assert!(
        matches!(java.kind(db),TypeKind::Applied{base,args,..} if base.is(db,WellKnownType::JavaLangClass) && matches!(args.as_ref(),[TypeArg::Invariant(inner)] if *inner==param))
    );
}
