// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixtures::{class, context};
use vlie_inference_context::state::{Candidate, CandidateResult, OwnTypeParams, TypeArgFit};
use vlie_inference_functional::kotlin_override_signatures::*;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

pub(crate) fn candidate<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    params: &[Type<'db>],
) -> Candidate<'db> {
    Candidate {
        name: ResolvedName::Member {
            owner,
            member_index: 0,
        },
        method_name: "test".into(),
        type_params: None,
        params: params.to_vec(),
        kotlin_mapping: None,
        result: CandidateResult::declared(Type::new_unit(db)),
        varargs: false,
        polymorphic_signature: false,
        throws: Vec::new(),
        thrown: Vec::new(),
        accessible: true,
        is_abstract: false,
        cls_subst: None,
        type_arg_fit: TypeArgFit::Fits,
        dispatch: None,
        called_on: None,
        extended: None,
    }
}

#[test]
fn signatures_compare_parameters_varargs_and_bounds() {
    let (mut fixture, file) = TestDb::single_kotlin("class A\nclass B\nfun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let a = class(ctx.db, "A");
    let b = class(ctx.db, "B");
    let left = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner: a, index: 0 },
        Nullability::Nullable,
    );
    let right = Type::new(
        ctx.db,
        TypeKind::TypeParam { owner: b, index: 0 },
        Nullability::NotNull,
    );
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let long = Type::new_primitive(ctx.db, PrimitiveType::Long);
    let mut first = candidate(ctx.db, a, &[left]);
    let mut second = candidate(ctx.db, b, &[right]);
    first.type_params = Some(OwnTypeParams {
        owner: a,
        names: Box::new(["T".into()]),
        bounds: vec![vec![int]],
        rigid_params: None,
    });
    second.type_params = Some(OwnTypeParams {
        owner: b,
        names: Box::new(["U".into()]),
        bounds: vec![vec![int]],
        rigid_params: None,
    });
    assert!(same_signature(&ctx, &first, &second));
    second.varargs = true;
    assert!(!same_signature(&ctx, &first, &second));
    second.varargs = false;
    second.type_params.as_mut().unwrap().bounds[0][0] = long;
    assert!(!same_signature(&ctx, &first, &second));
    second.type_params.as_mut().unwrap().bounds[0][0] = int;
    second.params.push(long);
    assert!(!same_signature(&ctx, &first, &second));
}

#[test]
fn array_erasure_preserves_explicit_primitive_storage() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let long = Type::new_primitive(ctx.db, PrimitiveType::Long);
    assert_eq!(
        erased_array_component(&ctx, long, None, Some(PrimitiveType::Int)),
        int
    );
    let array = Type::new(ctx.db, TypeKind::Array(int), Nullability::Nullable);
    let erased = erased_override_array(&ctx, array, None).expect("array erasure");
    assert!(matches!(erased.kind(ctx.db), TypeKind::Array(element) if *element == int));
    assert_eq!(erased.nullability(ctx.db), Nullability::NotNull);
    assert_eq!(erased_override_array(&ctx, int, None), None);
}

#[test]
fn array_erasure_distinguishes_primitive_arrays_from_boxed_element_arrays() {
    use crate::fixtures::applied;
    use vlie_item_tree::{Name, PrimitiveType as RawPrimitive, TypeRef};
    use vlie_type_model::TypeArg;
    let (mut fixture, file) = TestDb::single_kotlin("class Box<T>\nfun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 1, 0);
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let raw_int_array = TypeRef::Array {
        element: Box::new(TypeRef::Primitive(RawPrimitive::Int)),
        nullable: Nullability::Unknown,
    };
    let raw_boxed_array = TypeRef::Array {
        element: Box::new(TypeRef::named(
            [Name::new("java"), Name::new("lang")],
            Name::new("Integer"),
        )),
        nullable: Nullability::Unknown,
    };
    let array = Type::new(ctx.db, TypeKind::Array(int), Nullability::NotNull);
    let primitive = erased_override_array(&ctx, array, Some(&raw_int_array)).expect("int array");
    let boxed = erased_override_array(&ctx, array, Some(&raw_boxed_array)).expect("boxed array");
    assert!(matches!(primitive.kind(ctx.db), TypeKind::Array(component) if *component == int));
    assert!(
        matches!(boxed.kind(ctx.db), TypeKind::Array(component) if !matches!(component.kind(ctx.db), TypeKind::Primitive(_)))
    );
    assert_ne!(primitive, boxed);
    let builtin = |name| {
        vlie_declaration_index::kotlin_builtin_type_id_in_view(ctx.db, ctx.view, name)
            .expect("builtin type")
    };
    for p in PrimitiveType::ALL {
        let expected = Type::new_primitive(ctx.db, p);
        let name = p
            .kotlin_array_class_name()
            .strip_prefix("kotlin.")
            .expect("qualified name");
        let kotlin_array = applied(ctx.db, builtin(name), vec![]);
        assert!(
            matches!(erased_override_array(&ctx, kotlin_array, None).expect("primitive array").kind(ctx.db), TypeKind::Array(component) if *component == expected)
        );
    }
    let object_array = applied(
        ctx.db,
        builtin("Array"),
        vec![TypeArg::Invariant(ctx.value_type(PrimitiveType::Int))],
    );
    assert!(
        matches!(erased_override_array(&ctx, object_array, None).expect("boxed array").kind(ctx.db), TypeKind::Array(component) if !matches!(component.kind(ctx.db), TypeKind::Primitive(_)))
    );
}

#[test]
fn array_erasure_recurses_into_multidimensional_components() {
    let (mut fixture, file) = TestDb::single_kotlin("fun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 0, 0);
    let long = Type::new_primitive(ctx.db, PrimitiveType::Long);
    let first = Type::new(ctx.db, TypeKind::Array(long), Nullability::Nullable);
    let outer = Type::new(ctx.db, TypeKind::Array(first), Nullability::Nullable);
    let erased = erased_override_array(&ctx, outer, None).expect("nested array");
    let TypeKind::Array(inner) = erased.kind(ctx.db) else {
        panic!("outer array");
    };
    assert_eq!(inner.nullability(ctx.db), Nullability::NotNull);
    assert!(matches!(inner.kind(ctx.db), TypeKind::Array(component) if *component == long));
}

#[test]
fn signature_bounds_and_parameter_counts_are_independent() {
    let (mut fixture, file) = TestDb::single_kotlin("class A\nclass B\nfun f() {}");
    fixture.seal_workspace();
    let ctx = context(fixture.db(), file, 2, 0);
    let owner = class(ctx.db, "A");
    let int = Type::new_primitive(ctx.db, PrimitiveType::Int);
    let long = Type::new_primitive(ctx.db, PrimitiveType::Long);
    let mut a = candidate(ctx.db, owner, &[int]);
    let mut b = candidate(ctx.db, owner, &[long]);
    assert!(!same_signature(&ctx, &a, &b));
    b.params[0] = int;
    assert!(same_signature(&ctx, &a, &b));
    a.type_params = Some(OwnTypeParams {
        owner,
        names: Box::new(["T".into()]),
        bounds: vec![vec![int]],
        rigid_params: None,
    });
    assert!(!same_signature(&ctx, &a, &b));
    b.type_params = Some(OwnTypeParams {
        owner: class(ctx.db, "B"),
        names: Box::new(["U".into()]),
        bounds: vec![vec![int, long]],
        rigid_params: None,
    });
    assert!(!same_signature(&ctx, &a, &b));
}
