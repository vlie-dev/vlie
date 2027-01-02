// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::{KotlinCompilerVersion, TargetVersions};
use vlie_hir_queries::Expr;
use vlie_inference_flow_attribution::refinements_conditions::extract_narrowings;
use vlie_inference_flow_facts::Narrowing;
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{Nullability, Type, TypeKind};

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
        (
            "expect interface Marker\nclass Plain : Marker",
            2,
            "Plain",
            true,
        ),
        ("value class Value(val n: Int)", 1, "Value", false),
        ("expect class Expect", 1, "Expect", false),
        (
            "class Extension { fun String.equals(other: Any?) = true }",
            1,
            "Extension",
            true,
        ),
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
            r#"package kotlin
            open class Any { open fun equals(other: Any?): Boolean = false }
            abstract class Enum<E> : Any()"#,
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
    for (compiler, bound, narrows) in [
        (KotlinCompilerVersion::new(2, 3, 21), "Marker", true),
        (KotlinCompilerVersion::new(2, 4, 0), "Marker", false),
        (KotlinCompilerVersion::new(2, 4, 0), "Plain", true),
    ] {
        let source = format!(
            "interface Marker\nclass Plain\nclass Generic<T : {bound}>\n\
             fun f(a: Any?, b: Any) = a == b"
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
            TypeKind::TypeParam {
                owner: *owner,
                index: 0,
            },
            Nullability::NotNull,
        );
        let any = named(&ctx, "kotlin", "Any", Nullability::NotNull);
        record(&mut ctx, lhs, parameter);
        record(&mut ctx, rhs, any);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        let expected = narrows
            .then_some((local(&ctx, "b"), Narrowing::IsType(parameter)))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(yes, expected, "{compiler:?}, {bound}");
        assert!(no.is_empty(), "{compiler:?}, {bound}");
    }
}

#[test]
fn java_reference_equality_does_not_transfer_kotlin_equal_type_facts() {
    for java in [false, true] {
        let (mut fixture, sf) = if java {
            TestDb::single_java(
                "class A { boolean f(B b, A a) { return b == a; } } \
                 final class B extends A {}",
            )
        } else {
            TestDb::single_kotlin("open class A\nclass B: A()\nfun f(b: B, a: A) = b == a")
        };
        fixture.add_java("package java.lang; public class Object {}");
        fixture.add_kotlin("package kotlin\nopen class Any");
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, if java { 0 } else { 2 });
        let id = expr(&ctx, |e| matches!(e, Expr::BinaryOp { .. }));
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("comparison");
        };
        let a = named(&ctx, "", "A", Nullability::NotNull);
        let b = named(&ctx, "", "B", Nullability::NotNull);
        record(&mut ctx, lhs, b);
        record(&mut ctx, rhs, a);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        let expected = (!java)
            .then_some((local(&ctx, "a"), Narrowing::IsType(b)))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(yes, expected, "java={java}");
        assert!(no.is_empty(), "java={java}");
    }
}

#[test]
fn equality_refines_non_null_left_with_nullable_right_type_without_propagating_nullability() {
    let (mut fixture, sf) =
        TestDb::single_kotlin("open class A\nclass B: A()\nfun f(a: A, b: B?) = a === b");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 2);
    let id = ctx.bwsm.body.body_expr.expect("comparison");
    let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
        panic!("comparison");
    };
    let a = named(&ctx, "", "A", Nullability::NotNull);
    let b = named(&ctx, "", "B", Nullability::Nullable);
    record(&mut ctx, lhs, a);
    record(&mut ctx, rhs, b);
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    let a_place = local(&ctx, "a");
    let b_place = local(&ctx, "b");
    assert_eq!(
        yes,
        [
            (b_place.clone(), Narrowing::NotNull),
            (
                a_place,
                Narrowing::IsType(b.with_top_nullability(db, Nullability::NotNull))
            ),
            (b_place, Narrowing::IsType(a))
        ]
    );
    assert!(no.is_empty());
}

#[test]
fn right_operand_write_drops_left_equal_type_fact() {
    let source = "open class A\nclass B: A()\n\
        fun f(p: A, b: B) { var a = p; a === run { a = p; b } }";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 2);
    let id = expr(&ctx, |e| {
        matches!(
            e,
            Expr::BinaryOp {
                op: vlie_hir_queries::BinaryOp::RefEq,
                ..
            }
        )
    });
    let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
        panic!("comparison");
    };
    let a = named(&ctx, "", "A", Nullability::NotNull);
    let b = named(&ctx, "", "B", Nullability::NotNull);
    record(&mut ctx, lhs, a);
    record(&mut ctx, rhs, b);
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert!(yes.is_empty());
    assert!(no.is_empty());
}

#[test]
fn numeric_literal_identity_and_ordinary_numeric_equality_do_not_transfer_types() {
    for (condition, literal) in [("1 === b", true), ("a == b", false)] {
        let source = format!("fun f(a: Int, b: Any) = {condition}");
        let (mut fixture, sf) = TestDb::single_kotlin(&source);
        fixture.add_kotlin("package kotlin\nopen class Any\nclass Int");
        fixture.seal_workspace();
        let db = fixture.db();
        let mut ctx = context(db, sf, 0);
        let id = ctx.bwsm.body.body_expr.expect("comparison");
        let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
            panic!("comparison");
        };
        let number = named(&ctx, "kotlin", "Int", Nullability::NotNull);
        let any = named(&ctx, "kotlin", "Any", Nullability::NotNull);
        record(&mut ctx, lhs, number);
        record(&mut ctx, rhs, any);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
        let expected = literal
            .then_some((local(&ctx, "b"), Narrowing::NotNull))
            .into_iter()
            .collect::<Vec<_>>();
        assert_eq!(yes, expected, "{condition}");
        assert!(no.is_empty(), "{condition}");
    }
}

#[test]
fn kotlin_equality_of_final_java_class_ignores_static_equals_method() {
    let (mut fixture, sf) = TestDb::single_kotlin("fun f(a: J, b: Any) = a == b");
    fixture.add_java(
        "package java.lang; public class Object { \
         public boolean equals(Object o) { return false; } }",
    );
    fixture.add_java(
        "public final class J { public static boolean equals(Object other) { return true; } }",
    );
    fixture.add_kotlin("package kotlin\nopen class Any");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 0);
    let id = ctx.bwsm.body.body_expr.expect("comparison");
    let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[id] else {
        panic!("comparison");
    };
    let j = named(&ctx, "", "J", Nullability::NotNull);
    let any = named(&ctx, "kotlin", "Any", Nullability::NotNull);
    record(&mut ctx, lhs, j);
    record(&mut ctx, rhs, any);
    let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, id, |_| None);
    assert_eq!(yes, [(local(&ctx, "b"), Narrowing::IsType(j))]);
    assert!(no.is_empty());
}

#[test]
fn residual_compound_equality_requires_an_identity_comparing_bound() {
    let source = "interface Marker\nclass Plain: Marker\nopen class Open: Marker\nfun f(a: Any, b: Any) = a == b";
    let (mut fixture, sf) = TestDb::single_kotlin(source);
    fixture.add_kotlin("package kotlin\nopen class Any");
    fixture.seal_workspace();
    let db = fixture.db();
    let mut ctx = context(db, sf, 3);
    let comparison = ctx.bwsm.body.body_expr.expect("comparison");
    let Expr::BinaryOp { lhs, rhs, .. } = ctx.bwsm.body.exprs[comparison] else {
        panic!("comparison");
    };
    let marker = named(&ctx, "", "Marker", Nullability::NotNull);
    let any = named(&ctx, "kotlin", "Any", Nullability::NotNull);
    record(&mut ctx, rhs, any);
    for (class, narrows) in [("Plain", true), ("Open", false)] {
        let class = named(&ctx, "", class, Nullability::NotNull);
        let compound = Type::new(db, TypeKind::Intersection(Box::new([marker, class])), Nullability::NotNull);
        record(&mut ctx, lhs, compound);
        let (yes, no) = extract_narrowings::<InferenceWalk>(&ctx, comparison, |_| None);
        let expected = narrows.then_some((local(&ctx, "b"), Narrowing::IsType(compound))).into_iter().collect::<Vec<_>>();
        assert_eq!(yes, expected, "{class:?}");
        assert!(no.is_empty());
    }
}
