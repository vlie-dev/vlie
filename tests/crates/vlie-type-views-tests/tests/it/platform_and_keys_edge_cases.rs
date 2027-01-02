// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Edge-case unit tests for `platform_reading`, `owner_subst`, and `type_keys`.

use std::collections::BTreeMap;

use rustc_hash::FxHashSet;
use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_salsa::{Compilation, CompilationId, FileCompilations, TestDb};
use vlie_type_model::{
    CaptureBounds, CaptureSite, IntegerConstant, Nullability, PrimitiveType, Type, TypeArg,
    TypeKind, WarningEnhancementOrigin,
};
use vlie_type_views::owner_subst::{rename_owner_type_params, substitute_owner_type_params};
use vlie_type_views::platform_reading::{
    canonicalize_identities_in_view, canonicalize_type_in_view,
};
use vlie_type_views::type_keys::{canonical_type_key, collect_type_variable_owners, raw};

use crate::{applied, synthetic_id};

#[test]
fn canonicalize_type_in_java_view_never_projects_java_primitives_or_arrays() {
    let (mut db, java_sf) = TestDb::single_java("class Host {}");
    db.seal_workspace();
    let db = db.db();
    let java_view = ClassViewKey::of_file(db, java_sf.file_id(db));

    let j_int = Type::new_primitive(db, PrimitiveType::Int);
    let j_void = Type::new_unit(db);
    let j_arr = Type::new(db, TypeKind::Array(j_int), Nullability::NotNull);
    for ty in [j_int, j_void, j_arr] {
        assert_eq!(canonicalize_type_in_view(db, java_view, ty), ty);
        assert_eq!(canonicalize_identities_in_view(db, java_view, ty), ty);
    }
}

#[test]
fn canonicalize_identities_covers_single_field_mutations_in_applied_and_captured() {
    let mut db = TestDb::new();
    let (_, common_file) = db.add_kotlin("package kmp\nexpect class Swap\nclass Keep<A>");
    let (_, jvm_file) = db.add_kotlin("package kmp\nactual class Swap");
    db.seal_workspace();

    let common_id = CompilationId {
        module: "m".into(),
        name: "common".into(),
    };
    let jvm_id = CompilationId {
        module: "m".into(),
        name: "jvm".into(),
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([(common_file, common_id.clone()), (jvm_file, jvm_id.clone())]),
        BTreeMap::from([
            (common_id.clone(), Compilation::default()),
            (
                jvm_id,
                Compilation {
                    depends_on: vec![common_id.clone()],
                    kmp_depends_on: vec![common_id],
                    ..Compilation::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);
    let db = db.db();
    let common_view = ClassViewKey::of_file(db, common_file);
    let jvm_view = ClassViewKey::of_file(db, jvm_file);

    let swap_exp = resolve_type_id_in_view(db, common_view, "kmp", "Swap").unwrap();
    let swap_act = resolve_type_id_in_view(db, jvm_view, "kmp", "Swap").unwrap();
    let keep_id = resolve_type_id_in_view(db, common_view, "kmp", "Keep").unwrap();

    let exp_ty = raw(db, swap_exp);
    let act_ty = raw(db, swap_act);
    let keep_ty = raw(db, keep_id);

    // Applied: only base changes (args unchanged, cloned path).
    let base_only = applied(
        db,
        swap_exp,
        vec![TypeArg::Invariant(keep_ty)],
        Nullability::NotNull,
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, base_only),
        applied(
            db,
            swap_act,
            vec![TypeArg::Invariant(keep_ty)],
            Nullability::NotNull,
        )
    );

    // Applied: only outer changes.
    let outer_only = Type::new(
        db,
        TypeKind::Applied {
            base: keep_id,
            args: Box::new([TypeArg::Invariant(keep_ty)]),
            outer: Some(exp_ty),
        },
        Nullability::NotNull,
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, outer_only),
        Type::new(
            db,
            TypeKind::Applied {
                base: keep_id,
                args: Box::new([TypeArg::Invariant(keep_ty)]),
                outer: Some(act_ty),
            },
            Nullability::NotNull,
        )
    );

    // Function: only receiver changes (params unchanged, cloned path).
    let fn_recv_only = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(exp_ty),
            params: Box::new([keep_ty]),
            ret: keep_ty,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        canonicalize_identities_in_view(db, jvm_view, fn_recv_only),
        Type::new(
            db,
            TypeKind::Function {
                receiver: Some(act_ty),
                params: Box::new([keep_ty]),
                ret: keep_ty,
                suspend: false,
            },
            Nullability::NotNull,
        )
    );

    // Captured: only owner changes (siblings unchanged, cloned path).
    let cap_owner_only = Type::new(
        db,
        TypeKind::Captured {
            owner: swap_exp,
            index: 0,
            upper: keep_ty,
            lower: None,
            site: CaptureSite::Receiver,
            siblings: Box::new([CaptureBounds {
                index: 1,
                upper: keep_ty,
                lower: None,
            }]),
        },
        Nullability::NotNull,
    );
    let mapped_cap = canonicalize_identities_in_view(db, jvm_view, cap_owner_only);
    assert!(matches!(
        mapped_cap.kind(db),
        TypeKind::Captured { owner, .. } if *owner == swap_act
    ));

    // Captured: only siblings change (owner/upper/lower unchanged).
    let cap_sib_only = Type::new(
        db,
        TypeKind::Captured {
            owner: keep_id,
            index: 0,
            upper: keep_ty,
            lower: None,
            site: CaptureSite::Argument(0),
            siblings: Box::new([CaptureBounds {
                index: 1,
                upper: keep_ty,
                lower: Some(exp_ty),
            }]),
        },
        Nullability::NotNull,
    );
    let mapped_sib = canonicalize_identities_in_view(db, jvm_view, cap_sib_only);
    let TypeKind::Captured { siblings, .. } = mapped_sib.kind(db) else {
        panic!("expected Captured");
    };
    assert_eq!(siblings[0].lower, Some(act_ty));

    // Diamond DAG memoization under canonicalization.
    let mut dag = exp_ty;
    for _ in 0..35 {
        dag = applied(
            db,
            keep_id,
            vec![TypeArg::Invariant(dag), TypeArg::Invariant(dag)],
            Nullability::NotNull,
        );
    }
    let mapped_dag = canonicalize_identities_in_view(db, jvm_view, dag);
    let mut cursor = mapped_dag;
    for _ in 0..35 {
        let TypeKind::Applied { args, .. } = cursor.kind(db) else {
            panic!("expected Keep");
        };
        assert_eq!(args[0], args[1]);
        cursor = args[0].inner().unwrap();
    }
    assert_eq!(cursor, act_ty);
}

#[test]
fn owner_subst_rewrites_intersection_flexible_and_warning_enhancement_positions() {
    let db = TestDb::new();
    let db = db.db();
    let owner = synthetic_id(db, "p", &["Owner"]);
    let to = synthetic_id(db, "p", &["Renamed"]);
    let tp0 = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let str_ty = raw(db, synthetic_id(db, "p", &["Str"]));

    let compound = Type::new(
        db,
        TypeKind::Flexible {
            lower: Type::new(
                db,
                TypeKind::Intersection(Box::new([tp0, raw(db, owner)])),
                Nullability::NotNull,
            ),
            upper: tp0.or_null(db),
        },
        Nullability::Unknown,
    )
    .with_warning_enhancement(db, tp0, WarningEnhancementOrigin::JavaAnnotation);

    let subst = substitute_owner_type_params(db, owner, compound, &[str_ty], None);
    let TypeKind::Flexible { lower, upper } = subst.kind(db) else {
        panic!("expected Flexible");
    };
    assert_eq!(*upper, str_ty.or_null(db));
    assert_eq!(
        lower.kind(db),
        &TypeKind::Intersection(Box::new([str_ty, raw(db, owner)]))
    );
    assert_eq!(subst.warning_enhancement(db).map(|w| w.ty), Some(str_ty));

    let renamed = rename_owner_type_params(db, owner, to, 1, compound, None);
    let renamed_tp0 = Type::new(
        db,
        TypeKind::TypeParam {
            owner: to,
            index: 0,
        },
        Nullability::NotNull,
    );
    assert_eq!(
        renamed.warning_enhancement(db).map(|w| w.ty),
        Some(renamed_tp0)
    );
}

#[test]
fn canonical_type_key_and_owner_collection_cover_remaining_structural_variants() {
    let db = TestDb::new();
    let db = db.db();
    let base = synthetic_id(db, "p", &["Outer", "Inner"]);
    let outer = raw(db, synthetic_id(db, "p", &["Outer"]));
    let int = Type::new_primitive(db, PrimitiveType::Int);

    // Applied with BOTH outer and args.
    let both = Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([TypeArg::Invariant(int)]),
            outer: Some(outer),
        },
        Nullability::NotNull,
    );
    let no_outer = applied(
        db,
        base,
        vec![TypeArg::Invariant(int)],
        Nullability::NotNull,
    );
    assert_ne!(
        canonical_type_key(db, both),
        canonical_type_key(db, no_outer)
    );

    // Function with receiver and empty params vs receiver and params vs no receiver.
    let fn_recv_only = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(int),
            params: Box::new([]),
            ret: Type::new_unit(db),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let fn_param_only = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([int]),
            ret: Type::new_unit(db),
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_ne!(
        canonical_type_key(db, fn_recv_only),
        canonical_type_key(db, fn_param_only)
    );

    // IntegerLiteral with None value vs Some(0) vs Some(u128::MAX).
    let lit_none = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: None,
            unsigned: false,
        }),
        Nullability::NotNull,
    );
    let lit_max = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(i64::MAX),
            unsigned: true,
        }),
        Nullability::NotNull,
    );
    assert_ne!(
        canonical_type_key(db, lit_none),
        canonical_type_key(db, lit_max)
    );

    // Diamond DAG owner collection visits shared subtrees once.
    let owner = synthetic_id(db, "p", &["Shared"]);
    let mut dag = Type::new(
        db,
        TypeKind::TypeParam { owner, index: 0 },
        Nullability::NotNull,
    );
    let pair = synthetic_id(db, "p", &["Pair"]);
    for _ in 0..40 {
        dag = applied(
            db,
            pair,
            vec![TypeArg::Invariant(dag), TypeArg::Invariant(dag)],
            Nullability::NotNull,
        );
    }
    let mut owners = FxHashSet::default();
    collect_type_variable_owners(db, dag, &mut owners);
    assert_eq!(owners.len(), 1);
    assert!(owners.contains(&owner));
}
