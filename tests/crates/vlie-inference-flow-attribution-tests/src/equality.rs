// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_queries::Expr;
use vlie_inference_flow_attribution::refinements_conditions::extract_narrowings;
use vlie_inference_flow_facts::Narrowing;
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{Nullability, Type};

use crate::fixture::{context, expr, local, named, record};

#[test]
fn equal_non_null_operand_narrows_nullable_string_to_non_null() {
    for op in ["==", "==="] {
        let source = format!("fun f(s: String?, a: Any) = s {op} a");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("comparison");
        };
        let nullable_string = named(&ctx, "kotlin", "String", Nullability::Nullable);
        let string = named(&ctx, "kotlin", "String", Nullability::NotNull);
        let any = named(&ctx, "kotlin", "Any", Nullability::NotNull);
        record(&mut ctx, lhs, nullable_string);
        record(&mut ctx, rhs, any);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        assert!(yes.contains(&(local(&ctx, "a"), Narrowing::IsType(string))));
        assert!(no.is_empty());
    }
}

#[test]
fn structural_equality_of_open_classes_does_not_infer_operand_types() {
    for (op, identity) in [("==", false), ("===", true)] {
        let source = format!("open class A\nclass B: A()\nfun f(a: A, b: B) = a {op} b");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 2);
        let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("comparison");
        };
        let a = named(&ctx, "", "A", Nullability::NotNull);
        let b = named(&ctx, "", "B", Nullability::NotNull);
        record(&mut ctx, lhs, a);
        record(&mut ctx, rhs, b);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        let expected = identity
            .then_some((local(&ctx, "a"), Narrowing::IsType(b)))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(yes, expected);
        assert!(no.is_empty());
    }
}

#[test]
fn nullable_pairs_literal_comparisons_and_unresolved_types_prove_no_equal_type() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(a: String?, b: Any?) = a === b");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
    let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
        panic!("comparison");
    };
    let a = named(&ctx, "kotlin", "String", Nullability::Nullable);
    let b = named(&ctx, "kotlin", "Any", Nullability::Nullable);
    record(&mut ctx, lhs, a);
    record(&mut ctx, rhs, b);
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert!(yes.is_empty() && no.is_empty());
    record(&mut ctx, lhs, Type::new_error(db));
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert!(yes.is_empty() && no.is_empty());

    let (mut fixture, sf) = TestDb::single_kotlin("fun f(a: Boolean?) = a == true");
    fixture.seal_workspace();
    let db = fixture.db();
    let ctx = context(db, sf, 0);
    let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert!(
        !yes.iter()
            .chain(&no)
            .any(|(_, fact)| matches!(fact, Narrowing::IsType(_)))
    );
}

#[test]
fn structural_equality_depends_on_the_effective_equals_declaration() {
    for (declarations, item, class, narrows) in [
        ("class Plain", 1, "Plain", true),
        ("enum class Mode { ON, OFF }", 1, "Mode", true),
        ("expect enum class Mode { ON, OFF }", 1, "Mode", false),
        ("interface Marker\nclass Plain : Marker", 2, "Plain", true),
        (
            "class Overloaded { fun equals(other: Overloaded) = true }",
            1,
            "Overloaded",
            true,
        ),
        (
            "class Replaced { override fun equals(other: Any?) = true }",
            1,
            "Replaced",
            false,
        ),
        (
            "open class Parent { override fun equals(other: Any?) = true }\nclass Child : Parent()",
            2,
            "Child",
            false,
        ),
        ("data class Data(val n: Int)", 1, "Data", false),
        ("class Broken : Missing()", 1, "Broken", false),
    ] {
        let source = format!("{declarations}\nfun f(a: {class}, b: Any) = a == b");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.add_kotlin(
            "package kotlin\nopen class Any { open fun equals(other: Any?): Boolean = false }\nabstract class Enum<E> : Any()",
        );
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, item);
        let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("comparison");
        };
        let declared = named(&ctx, "", class, Nullability::NotNull);
        let any = named(&ctx, "kotlin", "Any", Nullability::NotNull);
        record(&mut ctx, lhs, declared);
        record(&mut ctx, rhs, any);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        let expected = narrows
            .then_some((local(&ctx, "b"), Narrowing::IsType(declared)))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(yes, expected, "{declarations}");
        assert!(no.is_empty(), "{declarations}");
    }
}

#[test]
fn type_parameter_equality_depends_on_the_compiler_and_the_parameter_bound() {
    use vlie_core::{KotlinCompilerVersion, TargetVersions};
    use vlie_type_model::TypeKind;

    for (compiler, bound, narrows) in [
        (KotlinCompilerVersion::new(2, 3, 21), "Marker", true),
        (KotlinCompilerVersion::new(2, 4, 0), "Marker", false),
        (KotlinCompilerVersion::new(2, 4, 0), "Plain", true),
    ] {
        let source = format!(
            "interface Marker\nclass Plain\nclass Generic<T : {bound}>\nfun f(a: Any?, b: Any) = a == b"
        );
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.add_kotlin("package kotlin\nopen class Any");
        fixture.seal_workspace();
        let versions = vlie_salsa::LanguageVersions::new(
            fixture.db(),
            Default::default(),
            TargetVersions {
                kotlin_compiler: Some(compiler),
                ..Default::default()
            },
        );
        fixture.db_mut().set_language_versions(versions);
        let db = fixture.db();
        let mut ctx = context(db, sf, 3);
        let id = ctx.bwsm.body.body_expr.expect("comparison");
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("comparison");
        };
        let generic = named(&ctx, "", "Generic", Nullability::NotNull);
        let TypeKind::Applied { base: owner, .. } = generic.kind(db) else {
            panic!("generic class");
        };
        let parameter = Type::new(
            db,
            TypeKind::TypeParam { owner: *owner, index: 0 },
            Nullability::NotNull,
        );
        let any = named(&ctx, "kotlin", "Any", Nullability::NotNull);
        record(&mut ctx, lhs, parameter);
        record(&mut ctx, rhs, any);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        assert_eq!(
            yes.contains(&(local(&ctx, "b"), Narrowing::IsType(parameter))),
            narrows,
            "{compiler:?}, {bound}"
        );
        assert!(no.is_empty());
    }
}

#[test]
fn java_reference_equality_does_not_transfer_kotlin_equal_type_facts() {
    let (mut fixture, sf) = TestDb::single_java(
        "class C { boolean f(C a, Object b) { return a == b; } }",
    );
    fixture.add_java("package java.lang; public class Object {}");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
    let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
        panic!("comparison");
    };
    let class = named(&ctx, "", "C", Nullability::NotNull);
    let object = named(&ctx, "java.lang", "Object", Nullability::NotNull);
    record(&mut ctx, lhs, class);
    record(&mut ctx, rhs, object);
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert!(yes.is_empty());
    assert!(no.is_empty());
}
