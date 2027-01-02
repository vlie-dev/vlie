// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_inference_constraints::{Bound, BoundSource};
use vlie_inference_receiver_constraints::receiver_call_constraints::extract_postponed_bindings;
use vlie_salsa::{DeclOrigin, FqName, Language, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

fn concrete_type<'db>(db: &'db dyn vlie_salsa::Db, simple_name: &str) -> Type<'db> {
    let tid = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("test", &[simple_name]),
    );
    Type::new(
        db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

#[test]
fn extract_postponed_bindings_direct_match_records_binding() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() {}");
    db.seal_workspace();
    let ctx = crate::context(db.db(), sf);

    let id = InferVarId::new(7);
    let param_ty = Type::new(
        db.db(),
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let arg_ty = concrete_type(db.db(), "String");

    let mut out = Vec::new();
    extract_postponed_bindings(&ctx, param_ty, arg_ty, &mut out);
    assert_eq!(
        out,
        vec![(id, Bound::lower(arg_ty, BoundSource::Receiver))],
        "a bare `Postponed` parameter type must record its argument as a binding"
    );
}

#[test]
fn extract_postponed_bindings_leaves_null_to_a_nullable_parameter() {
    let (mut db, sf) = TestDb::single_kotlin("fun f() {}");
    db.seal_workspace();
    let ctx = crate::context(db.db(), sf);
    let id = InferVarId::new(7);
    let flavour = InferVarFlavour::BuilderReceiver;
    let string = concrete_type(db.db(), "String");
    let nullable_string = Type::new(db.db(), string.kind(db.db()).clone(), Nullability::Nullable);
    for (parameter, argument, bound) in [
        (Nullability::Nullable, nullable_string, string),
        (Nullability::Nullable, string, string),
        (Nullability::NotNull, nullable_string, nullable_string),
    ] {
        let param_ty = Type::new(db.db(), TypeKind::InferVar { id, flavour }, parameter);
        let mut out = Vec::new();
        extract_postponed_bindings(&ctx, param_ty, argument, &mut out);
        let bound = Bound::lower(bound, BoundSource::Receiver);
        assert_eq!(out, vec![(id, bound)], "{parameter:?} {argument:?}");
    }
}

#[test]
fn extract_postponed_bindings_preserves_nested_nullability() {
    for (language, (mut db, sf)) in [
        (Language::Kotlin, TestDb::single_kotlin("fun f() {}")),
        (
            Language::Java,
            TestDb::single_java("class Test { void f() {} }"),
        ),
    ] {
        db.seal_workspace();
        let ctx = crate::context(db.db(), sf);
        let db = db.db();
        let id = InferVarId::new(7);
        let variable = Type::new(
            db,
            TypeKind::InferVar {
                id,
                flavour: InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        );
        let element = concrete_type(db, "String").with_top_nullability(db, Nullability::Nullable);
        let non_null_box = Type::new(
            db,
            TypeKind::Applied {
                base: TypeId::new(
                    db,
                    DeclOrigin::Error,
                    FqName::from_segments("test", &["Box"]),
                ),
                args: Box::new([TypeArg::Invariant(element)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let nullable_box = non_null_box.with_top_nullability(db, Nullability::Nullable);
        let nullable_bound = if language == Language::Kotlin {
            non_null_box
        } else {
            nullable_box
        };

        for (param, actual, expected) in [
            (variable, nullable_box, nullable_box),
            (
                variable.with_top_nullability(db, Nullability::Nullable),
                nullable_box,
                nullable_bound,
            ),
            (
                variable.with_top_nullability(db, Nullability::Nullable),
                non_null_box,
                non_null_box,
            ),
        ] {
            let mut out = Vec::new();
            extract_postponed_bindings(&ctx, param, actual, &mut out);
            let expected = Bound::lower(expected, BoundSource::Receiver);
            assert_eq!(out, vec![(id, expected)], "{language:?} bound reduction");
        }
    }
}

#[test]
fn extract_postponed_bindings_nested_applied_match_records_binding() {
    // `Box<Postponed>` vs `Box<String>` — same base, one level of `Applied`
    // nesting — must extract the binding from the type-argument position.
    let (mut db, sf) = TestDb::single_kotlin("fun f() {}");
    db.seal_workspace();
    let ctx = crate::context(db.db(), sf);

    let id = InferVarId::new(3);
    let box_tid = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("test", &["Box"]),
    );
    let postponed = Type::new(
        db.db(),
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let param_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: box_tid,
            args: Box::new([TypeArg::Invariant(postponed)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let concrete = concrete_type(db.db(), "String");
    let arg_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: box_tid,
            args: Box::new([TypeArg::Invariant(concrete)]),
            outer: None,
        },
        Nullability::NotNull,
    );

    let mut out = Vec::new();
    extract_postponed_bindings(&ctx, param_ty, arg_ty, &mut out);
    assert_eq!(
        out,
        vec![(id, Bound::equal(concrete, BoundSource::Receiver))],
        "matching `Applied` bases must recurse into type-argument positions"
    );
}

#[test]
fn extract_postponed_bindings_mismatched_applied_base_records_nothing() {
    // Fix regression guard: `Box<Postponed>` (parameter) vs a *different*
    // `Applied` base (argument) must not zip the two type-argument lists
    // positionally — that pairing is only sound when both `Applied` types
    // share the same base `TypeId`. A mismatching base must contribute no
    // binding, not a guessed one.
    let (mut db, sf) = TestDb::single_kotlin("fun f() {}");
    db.seal_workspace();
    let ctx = crate::context(db.db(), sf);

    let id = InferVarId::new(5);
    let box_tid = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("test", &["Box"]),
    );
    let other_tid = TypeId::new(
        db.db(),
        DeclOrigin::Error,
        FqName::from_segments("test", &["SpecialContainer"]),
    );
    let postponed = Type::new(
        db.db(),
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let param_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: box_tid,
            args: Box::new([TypeArg::Invariant(postponed)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let concrete = concrete_type(db.db(), "String");
    let arg_ty = Type::new(
        db.db(),
        TypeKind::Applied {
            base: other_tid,
            args: Box::new([TypeArg::Invariant(concrete)]),
            outer: None,
        },
        Nullability::NotNull,
    );

    let mut out = Vec::new();
    extract_postponed_bindings(&ctx, param_ty, arg_ty, &mut out);
    assert!(
        out.is_empty(),
        "a differently-based `Applied` argument must not be zipped against the parameter's \
         type-argument list"
    );
}
