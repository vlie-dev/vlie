// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{context, java, kotlin};
use vlie_declaration_index::resolve_type_id;
use vlie_inference_receiver_lookup::operator_candidate_shapes::*;
use vlie_type_model::{InferTy, InferenceVarId, Type};

#[test]
fn unknown_operand_is_only_error_or_unsolved_variable() {
    let (fixture, _) = kotlin("fun f() {}");
    let db = fixture.db();
    assert!(is_unknown(db, &InferTy::Resolved(Type::new_error(db))));
    assert!(is_unknown(db, &InferTy::Var(InferenceVarId::new(0))));
    assert!(!is_unknown(db, &InferTy::Resolved(Type::new_unit(db))));
    assert!(!is_unknown(db, &InferTy::IntLiteral));
}

#[test]
fn method_shape_distinguishes_java_and_kotlin_source() {
    let (fixture, file) = java("class X { int field; void f(int a, int b) {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 1);
    let owner = resolve_type_id(db, "", "X").unwrap();
    assert_eq!(method_shape(&ctx, owner, 0), None);
    assert_eq!(method_shape(&ctx, owner, 1), Some(("f".into(), 2)));
    assert_eq!(method_shape(&ctx, owner, 10), None);
    assert!(!is_kotlin_function(&ctx, owner, 1));
    let (fixture, file) = kotlin("class X { fun f(a: Int) {} }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let owner = resolve_type_id(db, "", "X").unwrap();
    assert!(is_kotlin_function(&ctx, owner, 0));
    assert_eq!(method_shape(&ctx, owner, 0), Some(("f".into(), 1)));
}
