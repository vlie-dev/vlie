// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for type_arg_from_supertype_arg on type params, concrete args, arrays, and wildcards.

use super::*;

/// Migrated from `tests/crates/vlie-inference-tests/tests/restored/supertypes.rs`.
#[test]
fn stated_supertype_arg_applies_to_contravariant_and_skips_primitives() {
    let (mut db, _) = TestDb::single_java("class Item {}");
    db.seal_workspace();
    let db = db.db();
    let item_tid = resolve_type_id(db, "", "Item").expect("Item");
    let item_unknown = applied(db, item_tid, Vec::new(), None, Nullability::Unknown);
    let item_nullable = applied(db, item_tid, Vec::new(), None, Nullability::Nullable);
    let item_not_null = applied(db, item_tid, Vec::new(), None, Nullability::NotNull);

    let contra = [TypeArg::Contravariant(item_unknown)];
    let stated_nullable = SupertypeTypeArg::Stated {
        nullable: true,
        ty: Arc::new(SupertypeTypeArg::OwnTypeParam(0)),
    };
    let stated_not_null = SupertypeTypeArg::Stated {
        nullable: false,
        ty: Arc::new(SupertypeTypeArg::OwnTypeParam(0)),
    };
    assert_eq!(
        type_arg_from_supertype_arg(db, ClassViewKey::POOL, None, &contra, &stated_nullable),
        TypeArg::Contravariant(item_nullable),
    );
    assert_eq!(
        type_arg_from_supertype_arg(db, ClassViewKey::POOL, None, &contra, &stated_not_null),
        TypeArg::Contravariant(item_not_null),
    );

    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let unit_ty = Type::new_unit(db);
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[TypeArg::Invariant(int_ty)],
            &stated_nullable,
        ),
        TypeArg::Invariant(int_ty),
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[TypeArg::Invariant(unit_ty)],
            &stated_nullable,
        ),
        TypeArg::Invariant(unit_ty),
    );
}

#[test]
fn type_arg_from_supertype_arg_own_type_param_enclosing_wildcard_primitive_unresolved() {
    let (mut db, _) = TestDb::single_java("class A {} class B {} class Owner<T> {}");
    db.seal_workspace();
    let db = db.db();

    let a = bare(db, resolve_type_id(db, "", "A").unwrap());
    let b = bare(db, resolve_type_id(db, "", "B").unwrap());
    let owner = resolve_type_id(db, "", "Owner").unwrap();

    let current = [
        TypeArg::Invariant(a),
        TypeArg::Covariant(b),
        TypeArg::Contravariant(a),
        TypeArg::Star,
    ];

    // OwnTypeParam in bounds preserves variance; out of bounds returns Error.
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &current,
            &SupertypeTypeArg::OwnTypeParam(0),
        ),
        TypeArg::Invariant(a)
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &current,
            &SupertypeTypeArg::OwnTypeParam(1),
        ),
        TypeArg::Covariant(b)
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &current,
            &SupertypeTypeArg::OwnTypeParam(2),
        ),
        TypeArg::Contravariant(a)
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &current,
            &SupertypeTypeArg::OwnTypeParam(3),
        ),
        TypeArg::Star
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &current,
            &SupertypeTypeArg::OwnTypeParam(9),
        ),
        TypeArg::Invariant(Type::new_error(db))
    );

    // EnclosingTypeParam produces TypeParam { owner, index } NotNull.
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &current,
            &SupertypeTypeArg::EnclosingTypeParam { owner, index: 0 },
        ),
        TypeArg::Invariant(Type::new(
            db,
            TypeKind::TypeParam { owner, index: 0 },
            Nullability::NotNull,
        ))
    );

    // Wildcard -> Star; top-level Primitive & Unresolved -> Error.
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &current,
            &SupertypeTypeArg::Wildcard,
        ),
        TypeArg::Star
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &current,
            &SupertypeTypeArg::Primitive(ItemPrimitiveType::Int),
        ),
        TypeArg::Invariant(Type::new_error(db))
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &current,
            &SupertypeTypeArg::Unresolved,
        ),
        TypeArg::Invariant(Type::new_error(db))
    );
}

#[test]
fn type_arg_from_supertype_arg_concrete_with_nested_args_and_enclosing_qualifiers() {
    let (mut db, sf) = TestDb::single_java(
        "class Val {}\n\
         class Box<T> {}\n\
         class Outer<M> {\n\
             class Inner {}\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let val_tid = resolve_type_id(db, "", "Val").unwrap();
    let val_unknown = applied(db, val_tid, Vec::new(), None, Nullability::Unknown);
    let val_not_null = bare(db, val_tid);
    let box_tid = resolve_type_id(db, "", "Box").unwrap();
    let outer_tid = resolve_type_id(db, "", "Outer").unwrap();
    let inner_tid = declared_nested_type_id(db, outer_tid, "Inner").unwrap();

    // Concrete with nested OwnTypeParam: `Box<T>` with T = Val.
    let nested_arg = SupertypeTypeArg::Concrete(
        box_tid,
        Arc::from([SupertypeTypeArg::OwnTypeParam(0)]),
        None,
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            view,
            None,
            &[TypeArg::Invariant(val_not_null)],
            &nested_arg,
        ),
        TypeArg::Invariant(applied(
            db,
            box_tid,
            vec![TypeArg::Invariant(val_not_null)],
            None,
            Nullability::Unknown,
        ))
    );

    // Concrete inner class with explicit parameterized written_enclosing `Outer<Val>.Inner`.
    let written_param_enclosing = SupertypeTypeArg::Concrete(
        inner_tid,
        Arc::from([]),
        Some(Arc::new(SupertypeTypeArg::Concrete(
            outer_tid,
            Arc::from([SupertypeTypeArg::Concrete(val_tid, Arc::from([]), None)]),
            None,
        ))),
    );
    let resolved_with_param =
        type_arg_from_supertype_arg(db, view, Some(outer_tid), &[], &written_param_enclosing);
    let expected_outer_val = applied(
        db,
        outer_tid,
        vec![TypeArg::Invariant(val_unknown)],
        None,
        Nullability::Unknown,
    );
    assert_eq!(
        resolved_with_param,
        TypeArg::Invariant(applied(
            db,
            inner_tid,
            Vec::new(),
            Some(expected_outer_val),
            Nullability::Unknown,
        ))
    );

    // Concrete inner class with raw written_enclosing `Outer.Inner` -> erased Outer.
    let written_raw_enclosing = SupertypeTypeArg::Concrete(
        inner_tid,
        Arc::from([]),
        Some(Arc::new(SupertypeTypeArg::Concrete(
            outer_tid,
            Arc::from([]),
            None,
        ))),
    );
    let resolved_with_raw =
        type_arg_from_supertype_arg(db, view, Some(outer_tid), &[], &written_raw_enclosing);
    assert_eq!(
        resolved_with_raw,
        TypeArg::Invariant(applied(
            db,
            inner_tid,
            Vec::new(),
            Some(bare(db, outer_tid)),
            Nullability::Unknown,
        ))
    );

    // Concrete inner class with non-applied written_enclosing (Wildcard) -> outer: None.
    let written_non_applied = SupertypeTypeArg::Concrete(
        inner_tid,
        Arc::from([]),
        Some(Arc::new(SupertypeTypeArg::Wildcard)),
    );
    assert_eq!(
        type_arg_from_supertype_arg(db, view, Some(outer_tid), &[], &written_non_applied),
        TypeArg::Invariant(applied(
            db,
            inner_tid,
            Vec::new(),
            None,
            Nullability::Unknown,
        ))
    );

    // Concrete inner class named unqualified inside `Outer<M>` with `written_enclosing: None`:
    // substitutes `Outer`'s M using `current_args`!
    let unqualified_inner = SupertypeTypeArg::Concrete(inner_tid, Arc::from([]), None);
    let resolved_unqual = type_arg_from_supertype_arg(
        db,
        view,
        Some(outer_tid),
        &[TypeArg::Invariant(val_not_null)],
        &unqualified_inner,
    );
    let expected_subst_outer = applied(
        db,
        outer_tid,
        vec![TypeArg::Invariant(val_not_null)],
        None,
        Nullability::NotNull,
    );
    assert_eq!(
        resolved_unqual,
        TypeArg::Invariant(applied(
            db,
            inner_tid,
            Vec::new(),
            Some(expected_subst_outer),
            Nullability::Unknown,
        ))
    );

    // With `class: None`, no enclosing type is attached even when `written_enclosing` is Some.
    assert_eq!(
        type_arg_from_supertype_arg(db, view, None, &[], &written_param_enclosing),
        TypeArg::Invariant(applied(
            db,
            inner_tid,
            Vec::new(),
            None,
            Nullability::Unknown,
        ))
    );
}

#[test]
fn type_arg_from_supertype_arg_array_extends_super_and_stated() {
    let (mut db, sf) = TestDb::single_java("class Item {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    let item_tid = resolve_type_id(db, "", "Item").unwrap();
    let item_unknown = applied(db, item_tid, Vec::new(), None, Nullability::Unknown);
    let item_not_null = bare(db, item_tid);
    let item_nullable = applied(db, item_tid, Vec::new(), None, Nullability::Nullable);

    // Array of primitive stays Java array in Java view, projects to Kotlin BooleanArray in POOL.
    let bool_arr = SupertypeTypeArg::Array(Arc::new(SupertypeTypeArg::Primitive(
        ItemPrimitiveType::Boolean,
    )));
    assert_eq!(
        type_arg_from_supertype_arg(db, view, None, &[], &bool_arr),
        TypeArg::Invariant(Type::new(
            db,
            TypeKind::Array(Type::new_primitive(db, PrimitiveType::Boolean)),
            Nullability::Unknown,
        ))
    );
    assert!(matches!(
        type_arg_from_supertype_arg(db, ClassViewKey::POOL, None, &[], &bool_arr),
        TypeArg::Invariant(t) if matches!(t.kind(db), TypeKind::Applied { base, .. } if base.fqn(db).class_path.as_ref() == ["BooleanArray"])
    ));

    // Array of concrete.
    let item_arr = SupertypeTypeArg::Array(Arc::new(SupertypeTypeArg::Concrete(
        item_tid,
        Arc::from([]),
        None,
    )));
    assert_eq!(
        type_arg_from_supertype_arg(db, view, None, &[], &item_arr),
        TypeArg::Invariant(Type::new(
            db,
            TypeKind::Array(item_unknown),
            Nullability::Unknown,
        ))
    );

    // Array of unresolved -> Error; Array of wildcard -> Star.
    let err_arr = SupertypeTypeArg::Array(Arc::new(SupertypeTypeArg::Unresolved));
    assert_eq!(
        type_arg_from_supertype_arg(db, ClassViewKey::POOL, None, &[], &err_arr),
        TypeArg::Invariant(Type::new_error(db))
    );
    let wild_arr = SupertypeTypeArg::Array(Arc::new(SupertypeTypeArg::Wildcard));
    assert_eq!(
        type_arg_from_supertype_arg(db, ClassViewKey::POOL, None, &[], &wild_arr),
        TypeArg::Star
    );

    // Extends & Super of concrete, error, and wildcard.
    let concrete_item = Arc::new(SupertypeTypeArg::Concrete(item_tid, Arc::from([]), None));
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[],
            &SupertypeTypeArg::Extends(concrete_item.clone()),
        ),
        TypeArg::Covariant(item_unknown)
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[],
            &SupertypeTypeArg::Super(concrete_item),
        ),
        TypeArg::Contravariant(item_unknown)
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[],
            &SupertypeTypeArg::Extends(Arc::new(SupertypeTypeArg::Unresolved)),
        ),
        TypeArg::Invariant(Type::new_error(db))
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[],
            &SupertypeTypeArg::Super(Arc::new(SupertypeTypeArg::Unresolved)),
        ),
        TypeArg::Invariant(Type::new_error(db))
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[],
            &SupertypeTypeArg::Extends(Arc::new(SupertypeTypeArg::Wildcard)),
        ),
        TypeArg::Star
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[],
            &SupertypeTypeArg::Super(Arc::new(SupertypeTypeArg::Wildcard)),
        ),
        TypeArg::Star
    );

    // Stated on Invariant, Covariant, Star, Error, and IntegerLiteral.
    let stated_null = |inner| SupertypeTypeArg::Stated {
        nullable: true,
        ty: Arc::new(inner),
    };
    let stated_nn = |inner| SupertypeTypeArg::Stated {
        nullable: false,
        ty: Arc::new(inner),
    };
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[TypeArg::Invariant(item_unknown)],
            &stated_null(SupertypeTypeArg::OwnTypeParam(0)),
        ),
        TypeArg::Invariant(item_nullable)
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[TypeArg::Invariant(item_unknown)],
            &stated_nn(SupertypeTypeArg::OwnTypeParam(0)),
        ),
        TypeArg::Invariant(item_not_null)
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[TypeArg::Covariant(item_unknown)],
            &stated_null(SupertypeTypeArg::OwnTypeParam(0)),
        ),
        TypeArg::Covariant(item_nullable)
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[TypeArg::Star],
            &stated_null(SupertypeTypeArg::OwnTypeParam(0)),
        ),
        TypeArg::Star
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[],
            &stated_null(SupertypeTypeArg::Unresolved),
        ),
        TypeArg::Invariant(Type::new_error(db))
    );
    let int_lit = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(42),
            unsigned: false,
        }),
        Nullability::NotNull,
    );
    assert_eq!(
        type_arg_from_supertype_arg(
            db,
            ClassViewKey::POOL,
            None,
            &[TypeArg::Invariant(int_lit)],
            &stated_null(SupertypeTypeArg::OwnTypeParam(0)),
        ),
        TypeArg::Invariant(int_lit)
    );
}
