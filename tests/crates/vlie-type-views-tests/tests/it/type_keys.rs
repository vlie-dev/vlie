// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_type_views::type_keys`.

use rustc_hash::FxHashSet;
use vlie_salsa::TestDb;
use vlie_type_model::{
    CaptureBounds, CaptureSite, InferVarFlavour, InferVarId, IntegerConstant, Nullability,
    PrimitiveType, Type, TypeArg, TypeKind, WarningEnhancementOrigin,
};
use vlie_type_views::type_keys::{canonical_type_key, collect_type_variable_owners, raw};

use crate::{applied, synthetic_id};

#[test]
fn raw_builds_non_null_applied_without_args_or_outer() {
    let db = TestDb::new();
    let db = db.db();
    let base = synthetic_id(db, "java.util", &["List"]);
    let r = raw(db, base);
    assert_eq!(r.nullability(db), Nullability::NotNull);
    assert_eq!(
        r.kind(db),
        &TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        }
    );
}

#[test]
fn collect_type_variable_owners_walks_every_compound_position_and_warning_enhancement() {
    let db = TestDb::new();
    let db = db.db();

    let owners: Vec<_> = (0..11)
        .map(|i| synthetic_id(db, "p", &[&format!("O{i}")]))
        .collect();
    let tp = |i: usize| {
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: owners[i],
                index: 0,
            },
            Nullability::NotNull,
        )
    };

    let applied_ty = Type::new(
        db,
        TypeKind::Applied {
            base: synthetic_id(db, "p", &["Box"]),
            args: Box::new([
                TypeArg::Invariant(tp(0)),
                TypeArg::Covariant(tp(1)),
                TypeArg::Contravariant(tp(2)),
                TypeArg::Star,
            ]),
            outer: Some(tp(3)),
        },
        Nullability::NotNull,
    );
    let array_ty = Type::new(db, TypeKind::Array(tp(4)), Nullability::NotNull);
    let fn_ty = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(tp(5)),
            params: Box::new([tp(6)]),
            ret: tp(7),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let flex_ty = Type::new(
        db,
        TypeKind::Flexible {
            lower: tp(8),
            upper: tp(9),
        },
        Nullability::Unknown,
    );
    let cap_ty = Type::new(
        db,
        TypeKind::Captured {
            owner: synthetic_id(db, "p", &["CapOwner"]),
            index: 0,
            upper: flex_ty,
            lower: Some(array_ty),
            site: CaptureSite::Receiver,
            siblings: Box::new([CaptureBounds {
                index: 1,
                upper: applied_ty,
                lower: None,
            }]),
        },
        Nullability::NotNull,
    );
    let root = Type::new(
        db,
        TypeKind::Intersection(Box::new([fn_ty, cap_ty])),
        Nullability::NotNull,
    )
    .with_warning_enhancement(db, tp(10), WarningEnhancementOrigin::JavaAnnotation);

    let mut found = FxHashSet::default();
    collect_type_variable_owners(db, root, &mut found);
    for (i, owner) in owners.iter().enumerate() {
        assert!(found.contains(owner), "missing owner O{i}");
    }
    assert_eq!(found.len(), owners.len());

    // Leaf types without TypeParams yield empty set.
    let mut empty = FxHashSet::default();
    collect_type_variable_owners(db, Type::new_primitive(db, PrimitiveType::Int), &mut empty);
    collect_type_variable_owners(db, Type::new_error(db), &mut empty);
    assert!(empty.is_empty());
}

#[test]
fn canonical_type_key_distinguishes_every_kind_and_nullability() {
    let db = TestDb::new();
    let db = db.db();

    let list = synthetic_id(db, "java.util", &["List"]);
    let outer = synthetic_id(db, "p", &["Outer"]);
    let inner = synthetic_id(db, "p", &["Outer", "Inner"]);
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let long = Type::new_primitive(db, PrimitiveType::Long);

    let samples = vec![
        Type::new_error(db),
        Type::new_never(db, Nullability::NotNull),
        Type::null_type(db),
        Type::new_never(db, Nullability::Unknown),
        Type::new_unit(db),
        int,
        long,
        Type::new(
            db,
            TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(1),
                unsigned: false,
            }),
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::IntegerLiteral(IntegerConstant {
                value: Some(1),
                unsigned: true,
            }),
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: list,
                index: 0,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::InferVar {
                id: InferVarId::new(0),
                flavour: InferVarFlavour::Invocation,
            },
            Nullability::NotNull,
        ),
        raw(db, list),
        applied(
            db,
            list,
            vec![
                TypeArg::Invariant(int),
                TypeArg::Covariant(long),
                TypeArg::Contravariant(int),
                TypeArg::Star,
            ],
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::Applied {
                base: inner,
                args: Box::default(),
                outer: Some(raw(db, outer)),
            },
            Nullability::NotNull,
        ),
        Type::new(db, TypeKind::Array(int), Nullability::NotNull),
        Type::new(
            db,
            TypeKind::Function {
                receiver: Some(int),
                params: Box::new([long, int]),
                ret: Type::new_unit(db),
                suspend: true,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([long]),
                ret: Type::new_unit(db),
                suspend: false,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::Intersection(Box::new([int, long])),
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::Flexible {
                lower: int,
                upper: long,
            },
            Nullability::Unknown,
        ),
        Type::new(
            db,
            TypeKind::Captured {
                owner: list,
                index: 0,
                upper: raw(db, list),
                lower: Some(int),
                site: CaptureSite::Receiver,
                siblings: Box::new([CaptureBounds {
                    index: 1,
                    upper: raw(db, outer),
                    lower: None,
                }]),
            },
            Nullability::Unknown,
        ),
    ];

    let mut keys = FxHashSet::default();
    for ty in &samples {
        let key = canonical_type_key(db, *ty);
        assert!(!key.is_empty());
        assert!(keys.insert(key.clone()), "duplicate key {key} for {ty:?}");
    }
}

#[test]
fn canonical_type_key_is_deterministic_and_linear_on_diamonds() {
    let build = |reverse_intern_order: bool| {
        let db = TestDb::new();
        let db = db.db();
        if reverse_intern_order {
            // Intern unrelated noise types first to shift Salsa interning IDs.
            for i in 0..20 {
                let _ = raw(db, synthetic_id(db, "noise", &[&format!("N{i}")]));
            }
        }
        let pair = synthetic_id(db, "p", &["Pair"]);
        let mut node = raw(db, synthetic_id(db, "p", &["Leaf"]));
        // 40-level diamond DAG has 2^40 paths without memoization, 41 distinct nodes with it.
        for _ in 0..40 {
            node = applied(
                db,
                pair,
                vec![TypeArg::Invariant(node), TypeArg::Invariant(node)],
                Nullability::NotNull,
            );
        }
        canonical_type_key(db, node)
    };

    let k1 = build(false);
    let k2 = build(true);
    assert_eq!(k1, k2);
    assert!(k1.contains("@"), "expected DAG back-references in {k1}");
    assert!(
        k1.len() < 4_000,
        "diamond key must stay O(|V|), got {} bytes",
        k1.len()
    );
}
