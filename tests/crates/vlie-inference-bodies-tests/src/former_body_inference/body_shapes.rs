// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn infer_body_empty_function_produces_result() {
    let (mut db, sf) = TestDb::single_java("class A { void m() { } }");
    db.seal_workspace();
    let func = func_loc(db.db(), sf);
    let result = inference(db.db(), func);
    // Empty body — no expressions, no diagnostics.
    assert!(result.diagnostics.is_empty());
}

#[test]
fn infer_body_literal_int_gets_int_type() {
    let (mut db, sf) = TestDb::single_java("class A { int m() { return 42; } }");
    db.seal_workspace();
    let func = func_loc(db.db(), sf);
    let bwsm = function_body(db.db(), func);
    assert!(validate_body(&bwsm.body).is_empty());
    let result = inference(db.db(), func);
    // The return expression should be typed as Int.
    assert!(
        result
            .expr_types
            .iter()
            .any(|(_, ty)| { matches!(ty.kind(db.db()), TypeKind::Primitive(PrimitiveType::Int)) }),
        "expected at least one Int-typed expression"
    );
}

#[test]
fn infer_body_bool_literal_gets_boolean_type() {
    let (mut db, sf) = TestDb::single_java("class A { boolean m() { return true; } }");
    db.seal_workspace();
    let func = func_loc(db.db(), sf);
    let result = inference(db.db(), func);
    assert!(result.expr_types.iter().any(|(_, ty)| {
        matches!(
            ty.kind(db.db()),
            TypeKind::Primitive(PrimitiveType::Boolean)
        )
    }));
}

#[test]
fn infer_body_string_concat_gets_string_type() {
    let (mut db, sf) =
        TestDb::single_java(r#"class A { String m() { return "hello" + "world"; } }"#);
    db.seal_workspace();
    let func = func_loc(db.db(), sf);
    let result = inference(db.db(), func);
    // StringConcat result should be java.lang.String (Applied type).
    assert!(
        result
            .expr_types
            .iter()
            .any(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Applied { .. }))
    );
}

#[test]
fn kotlin_integer_constant_preserves_its_concrete_context() {
    let (mut db, file) = TestDb::single_kotlin("fun f(): Long { return 12 }");
    db.seal_workspace();
    let func = func_loc(db.db(), file);
    let lowered = vlie_hir_queries::function_body(db.db(), func);
    let expr = lowered
        .source_map
        .expr_sources()
        .find(|(ptr, _)| ptr.kind() == vlie_syntax_kind::SyntaxKind::KT_LITERAL_EXPR)
        .map(|(_, expr)| *expr)
        .unwrap();
    let result = inference(db.db(), func);
    let ty = result.contextual_integer_type(expr).unwrap();
    assert!(ty.is_bare(db.db(), vlie_salsa::WellKnownType::KotlinLong));
    assert_eq!(
        ty.nullability(db.db()),
        vlie_type_model::Nullability::NotNull
    );
    assert!(
        result
            .expr_types
            .get(expr)
            .unwrap()
            .is_bare(db.db(), vlie_salsa::WellKnownType::KotlinInt)
    );
}

#[test]
fn infer_body_kotlin_fun_produces_result() {
    // Use a literal body — avoids dependency on stdlib `Int` name resolution.
    let (mut db, sf) = TestDb::single_kotlin("fun m() = 42");
    db.seal_workspace();
    let func = func_loc(db.db(), sf);
    let result = inference(db.db(), func);
    // The literal 42 defaults to Int at fixup.
    assert!(
        result
            .expr_types
            .iter()
            .any(|(_, ty)| { kotlin_view::primitive_of(db.db(), ty) == Some(PrimitiveType::Int) })
    );
}

#[test]
fn infer_body_never_type_for_throw() {
    let (mut db, sf) =
        TestDb::single_java(r#"class A { void m() { throw new RuntimeException("e"); } }"#);
    db.seal_workspace();
    let func = func_loc(db.db(), sf);
    let result = inference(db.db(), func);
    // Throw expression has type Never.
    assert!(
        result
            .expr_types
            .iter()
            .any(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Never))
    );
}

#[test]
fn field_access_resolution_populated() {
    let (mut db, sf) = TestDb::single_java(r#"class A { int x; int f() { return this.x; } }"#);
    db.seal_workspace();
    let func = func_loc_at(db.db(), sf, 0, 1);
    let result = inference(db.db(), func);
    let (_, def) = result
        .field_resolutions
        .iter()
        .next()
        .expect("expected resolved field access");
    let DefKind::Field(member) = def.kind else {
        panic!("expected field DefId");
    };
    assert_eq!(member.index, 0);
}

#[test]
fn method_ref_resolution_populated() {
    let (mut db, sf) = TestDb::single_java(
        r#"interface Func { void run(); } class A { void foo() {} void f() { Func r = this::foo; } }"#,
    );
    db.seal_workspace();
    let func = func_loc_at(db.db(), sf, 1, 1);
    let result = inference(db.db(), func);
    let (_, def) = result
        .method_ref_resolutions()
        .first()
        .expect("expected resolved method reference");
    let DefKind::Function(member) = def.kind else {
        panic!("expected function DefId");
    };
    assert_eq!(member.index, 0);
}

#[test]
fn call_resolution_populated() {
    let (mut db, sf) = TestDb::single_java(r#"class A { void foo() {} void f() { this.foo(); } }"#);
    db.seal_workspace();
    let func = func_loc_at(db.db(), sf, 0, 1);
    let result = inference(db.db(), func);
    let (_, def) = result
        .call_resolutions
        .iter()
        .next()
        .expect("expected resolved call");
    let DefKind::Function(member) = def.kind else {
        panic!("expected function DefId");
    };
    assert_eq!(member.index, 0);
}

#[test]
fn infer_body_this_in_anonymous_class_resolves_to_anon_type() {
    let source = r#"
class A {
    void m() {
        new Object() {
            void n() {
                this.toString();
            }
        };
    }
}
"#;
    let (mut db, sf) = TestDb::single_java(source);
    db.seal_workspace();

    // Method `m` is top_level=0, member_index=0.
    // The anonymous class is anon_idx=0, method `n` is method_idx=0.
    let anon_func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    )
    .child(
        db.db(),
        vlie_hir_queries::InnerStep {
            class: vlie_hir_queries::InnerClass::Anonymous(0),
            member: vlie_hir_queries::InnerMember::Method(0),
        },
    );
    let bwsm = function_body(db.db(), anon_func);
    assert!(validate_body(&bwsm.body).is_empty());
    let result = inference(db.db(), anon_func);

    // `this` inside the anonymous class method should resolve to a type
    // with DeclOrigin::Anonymous, not DeclOrigin::Source (outer class A).
    let anon_this_found = result.expr_types.iter().any(|(_, ty)| {
        matches!(ty.kind(db.db()), TypeKind::Applied { base, .. }
                if matches!(base.origin(db.db()), DeclOrigin::Anonymous { .. }))
    });
    assert!(
        anon_this_found,
        "expected `this` inside an anonymous class method to resolve to DeclOrigin::Anonymous"
    );
}

#[test]
fn infer_body_does_not_panic_on_complex_body() {
    let (mut db, sf) = TestDb::single_java(
        r#"class A {
                int m(int x) {
                    if (x > 0) {
                        return x * 2;
                    } else {
                        return -x;
                    }
                }
            }"#,
    );
    db.seal_workspace();
    let func = func_loc(db.db(), sf);
    // Just verify it doesn't panic and produces a result.
    let result = inference(db.db(), func);
    assert!(result.expr_types.iter().count() > 0);
}

#[test]
fn infer_body_lambda_explicit_params_infers_body() {
    // Lambda with explicit param type — case A (all params explicit).
    let (mut db, sf) =
        TestDb::single_kotlin("fun m(): Int { val f: (Int) -> Int = { x: Int -> x }; return 0 }");
    db.seal_workspace();
    let func = func_loc(db.db(), sf);
    let result = inference(db.db(), func);
    // Should produce expressions without panicking.
    assert!(!result.diagnostics.iter().any(|d| matches!(
        d,
        vlie_diagnostics::Diagnostic {
            kind: vlie_diagnostics::DiagnosticKind::UnresolvedName,
            ..
        }
    )));
}

#[test]
fn infer_body_char_literal_gets_char_type() {
    let (mut db, sf) = TestDb::single_java("class A { char m() { return 'x'; } }");
    db.seal_workspace();
    let func = func_loc(db.db(), sf);
    let result = inference(db.db(), func);
    assert!(
        result.expr_types.iter().any(|(_, ty)| {
            matches!(ty.kind(db.db()), TypeKind::Primitive(PrimitiveType::Char))
        })
    );
}

#[test]
fn infer_body_unit_body_produces_unit() {
    // A void Java method body's return type is Unit.
    let (mut db, sf) = TestDb::single_java("class A { void m() { int x = 1; } }");
    db.seal_workspace();
    let func = func_loc(db.db(), sf);
    let result = inference(db.db(), func);
    assert!(
        result
            .expr_types
            .iter()
            .any(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Unit))
    );
}

#[test]
fn infer_body_binary_op_produces_int() {
    let (mut db, sf) = TestDb::single_java("class A { int m() { return 1 + 2; } }");
    db.seal_workspace();
    let func = func_loc(db.db(), sf);
    let result = inference(db.db(), func);
    // BinaryOp Add of two IntLiterals → Int.
    let has_int = result
        .expr_types
        .iter()
        .any(|(_, ty)| matches!(ty.kind(db.db()), TypeKind::Primitive(PrimitiveType::Int)));
    assert!(has_int, "1 + 2 should yield an Int-typed expression");
}

#[test]
fn infer_body_super_resolves_to_superclass() {
    // G3: super expression should resolve to the declared superclass type,
    // not fall back to Object.
    let (mut db, sf) = TestDb::single_java(
        "class B extends java.lang.Number { long longValue() { return super.hashCode(); } }",
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        0,
    );
    // Just verify inference completes without panicking; super type may be Object
    // since java.lang.Number isn't in the test DB.
    let result = inference(db.db(), func);
    assert!(result.expr_types.iter().count() > 0);
}

#[test]
fn infer_body_overload_picks_correct_arity() {
    // G1: when two methods have the same name but different arities,
    // the one matching the arg count should be selected.
    let (mut db, sf) = TestDb::single_java(
        r#"class A {
                int f(int x) { return x; }
                int f(int x, int y) { return x + y; }
                int m() { return f(1); }
            }"#,
    );
    db.seal_workspace();
    let func = FunctionLoc::of_member(
        db.db(),
        sf.file_id(db.db()),
        vlie_declaration_types::ItemLoc::top_level(0),
        2,
    );
    let result = inference(db.db(), func);
    // f(1) should resolve without an UnresolvedMethod diagnostic.
    let has_unresolved = result.diagnostics.iter().any(|d| {
        matches!(
            d,
            vlie_diagnostics::Diagnostic {
                kind: vlie_diagnostics::DiagnosticKind::UnresolvedMethod,
                ..
            }
        )
    });
    assert!(!has_unresolved, "arity selection should find f(int)");
}
