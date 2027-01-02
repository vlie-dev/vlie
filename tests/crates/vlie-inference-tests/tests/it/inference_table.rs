// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_inference_context::table::InferenceTable;
use vlie_salsa::Db;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, PrimitiveType, Type};

fn db() -> TestDb {
    TestDb::default()
}

#[test]
fn fresh_var_produces_distinct_ids() {
    let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = table.fresh_var();
    let b = table.fresh_var();
    assert_ne!(a, b);
}

#[test]
fn unify_two_vars() {
    let db = db();
    let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = table.fresh_var();
    let b = table.fresh_var();
    assert!(table.unify(db.db(), a.clone(), b.clone()));
    let ra = table.shallow_resolve(a);
    let rb = table.shallow_resolve(b);
    assert_eq!(ra, rb);
}

#[test]
fn unify_var_with_concrete() {
    let db = db();
    let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
    let v = table.fresh_var();
    let int = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Int));
    assert!(table.unify(db.db(), v.clone(), int.clone()));
    assert_eq!(table.shallow_resolve(v), int);
}

#[test]
fn unify_contradictory_concrete_returns_false() {
    let db = db();
    let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
    let v = table.fresh_var();
    let int = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Int));
    let bool_ty = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Boolean));
    assert!(table.unify(db.db(), v.clone(), int));
    assert!(!table.unify(db.db(), v, bool_ty));
}

#[test]
fn unify_rejects_numeric_literal_with_non_matching_type() {
    let db = db();
    let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
    let bool_ty = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Boolean));
    let double_ty = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Double));
    let byte_ty = InferTy::Resolved(Type::new_primitive(db.db(), PrimitiveType::Byte));
    assert!(!table.unify(db.db(), InferTy::IntLiteral, bool_ty.clone()));
    assert!(!table.unify(db.db(), InferTy::IntLiteral, double_ty.clone()));
    assert!(!table.unify(db.db(), InferTy::DoubleLiteral, bool_ty));
    assert!(!table.unify(db.db(), InferTy::DoubleLiteral, byte_ty.clone()));
    assert!(table.unify(db.db(), InferTy::IntLiteral, byte_ty));
    assert!(table.unify(db.db(), InferTy::DoubleLiteral, double_ty));
}

#[test]
fn peek_resolved_and_unconstrained_follow_union_find_chains() {
    let db = db();
    let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
    let a = table.fresh_var();
    let b = table.fresh_var();
    let c = table.fresh_var();
    assert!(table.is_wholly_unconstrained(&a));
    assert!(table.unify(db.db(), a.clone(), b.clone()));
    assert!(table.unify(db.db(), b.clone(), c.clone()));
    assert!(table.is_wholly_unconstrained(&a));
    assert_eq!(table.peek_resolved(&a, db.db()), None);
    let long_ty = Type::new_primitive(db.db(), PrimitiveType::Long);
    assert!(table.unify(db.db(), c, InferTy::Resolved(long_ty)));
    assert!(!table.is_wholly_unconstrained(&a));
    assert_eq!(table.peek_resolved(&a, db.db()), Some(long_ty));
    assert_eq!(
        table.resolve_completely(
            InferTy::IntLiteral,
            Some(&InferTy::Resolved(long_ty)),
            db.db()
        ),
        long_ty
    );
}

#[test]
fn resolve_completely_unsolved_var_gives_error() {
    let db = db();
    let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
    let v = table.fresh_var();
    let result = table.resolve_completely(v, None, db.db());
    assert_eq!(result, Type::new_error(db.db()));
}

/// What a Kotlin reader's literal of `primitive` is: a class.
fn kotlin_value(db: &dyn Db, primitive: PrimitiveType) -> Type<'_> {
    let ty = vlie_type_views::kotlin_view::value_type(
        db,
        vlie_declaration_index::ClassViewKey::POOL,
        primitive,
    );
    assert!(matches!(
        ty.kind(db),
        vlie_type_model::TypeKind::Applied { .. }
    ));
    ty
}

#[test]
fn resolve_completely_int_literal_defaults_to_int() {
    let db = db();
    let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
    let result = table.resolve_completely(InferTy::IntLiteral, None, db.db());
    assert_eq!(result, kotlin_value(db.db(), PrimitiveType::Int));
}

#[test]
fn resolve_completely_double_literal_defaults_to_double() {
    let db = db();
    let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
    let result = table.resolve_completely(InferTy::DoubleLiteral, None, db.db());
    assert_eq!(result, kotlin_value(db.db(), PrimitiveType::Double));
}

#[test]
fn resolve_completely_long_literal_stays_long() {
    let db = db();
    let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
    let result = table.resolve_completely(InferTy::LongLiteral, None, db.db());
    assert_eq!(result, kotlin_value(db.db(), PrimitiveType::Long));
}

#[test]
fn resolve_completely_float_literal_stays_float() {
    let db = db();
    let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
    let result = table.resolve_completely(InferTy::FloatLiteral, None, db.db());
    assert_eq!(result, kotlin_value(db.db(), PrimitiveType::Float));
}

#[test]
fn nullability_preserved_through_resolution() {
    // Primitives can't be Nullable; use null_type (Never?) which is a valid nullable.
    let db = db();
    let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
    let v = table.fresh_var();
    let nullable = InferTy::Resolved(Type::null_type(db.db()));
    assert!(table.unify(db.db(), v.clone(), nullable.clone()));
    assert_eq!(table.shallow_resolve(v), nullable);
}

#[test]
fn resolve_completely_follows_unified_expected_var() {
    let db = db();
    let mut table = InferenceTable::new(vlie_declaration_index::ClassViewKey::POOL);
    let exp_int = table.fresh_var();
    let long_ty = Type::new_primitive(db.db(), PrimitiveType::Long);
    assert!(table.unify(db.db(), exp_int.clone(), InferTy::Resolved(long_ty)));
    assert_eq!(
        table.resolve_completely(InferTy::IntLiteral, Some(&exp_int), db.db()),
        long_ty
    );

    let exp_float = table.fresh_var();
    let float_ty = Type::new_primitive(db.db(), PrimitiveType::Float);
    assert!(table.unify(db.db(), exp_float.clone(), InferTy::Resolved(float_ty)));
    assert_eq!(
        table.resolve_completely(InferTy::DoubleLiteral, Some(&exp_float), db.db()),
        float_ty
    );
}
