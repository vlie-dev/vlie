// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_inference_receiver_constraints::extension_receiver_match::receiver_accepts;
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

#[test]
fn extension_receiver_matches_subtypes_and_checks_invariant_arguments() {
    let (mut fixture, source) = TestDb::single_kotlin(
        "open class Base\nclass Derived : Base()\nclass Other\nclass Box<T>\nfun use() = 0",
    );
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let nominal = |name, args| {
        Type::new(
            db,
            TypeKind::Applied {
                base: vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", name).unwrap(),
                args,
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let base = nominal("Base", Box::new([]));
    let derived = nominal("Derived", Box::new([]));
    let other = nominal("Other", Box::new([]));
    assert!(receiver_accepts(&ctx, base, derived));
    assert!(receiver_accepts(&ctx, base, derived.or_null(db)));
    assert!(!receiver_accepts(&ctx, derived, base));
    assert!(!receiver_accepts(&ctx, base, other));
    assert!(receiver_accepts(&ctx, base, Type::new_error(db)));
    assert!(receiver_accepts(&ctx, Type::new_error(db), base));
    let box_of = |t| nominal("Box", Box::new([TypeArg::Invariant(t)]));
    assert!(receiver_accepts(&ctx, box_of(base), box_of(base)));
    assert!(!receiver_accepts(&ctx, box_of(base), box_of(derived)));
}

#[test]
fn open_receiver_arguments_compare_class_and_known_variance() {
    use vlie_type_model::{InferVarFlavour, InferVarId};
    let (mut fixture, source) = TestDb::single_kotlin(
        "open class Base\nclass Derived : Base()\nclass Other\nclass Box<T>\nclass OtherBox<T>\ninterface Producer<out T>\nfun use() = 0",
    );
    fixture.seal_workspace();
    let ctx = crate::context(fixture.db(), source);
    let db = ctx.db;
    let applied = |name, args| {
        Type::new(
            db,
            TypeKind::Applied {
                base: vlie_declaration_index::resolve_type_id_from(db, ctx.file, "", name).unwrap(),
                args,
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let base = applied("Base", Box::new([]));
    let derived = applied("Derived", Box::new([]));
    let other = applied("Other", Box::new([]));
    let open = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(1),
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    let box_of = |ty| applied("Box", Box::new([TypeArg::Invariant(ty)]));
    let producer = |ty| applied("Producer", Box::new([TypeArg::Invariant(ty)]));
    assert!(receiver_accepts(&ctx, box_of(open), box_of(base)));
    assert!(receiver_accepts(&ctx, box_of(base), box_of(open)));
    assert!(!receiver_accepts(
        &ctx,
        box_of(open),
        applied("OtherBox", Box::new([TypeArg::Invariant(base)]))
    ));
    assert!(receiver_accepts(&ctx, producer(base), producer(derived)));
    assert!(!receiver_accepts(&ctx, producer(derived), producer(base)));
    assert!(!receiver_accepts(&ctx, producer(base), producer(other)));
    assert!(receiver_accepts(&ctx, open, other));
    let any = ctx.value_type(vlie_type_model::PrimitiveType::Int);
    assert!(receiver_accepts(&ctx, Type::new_error(db), any));
}
