// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration, property, annotation, and block-context semantic type records.

use std::sync::Arc;

use vlie_core::type_record::{SemanticShape, TypeRole};
use vlie_hir_queries::{
    Expr, ExprTypeMap, FunctionLoc, InferenceExtras, InferenceResult, SparseMap, SparseSet,
};
use vlie_inference_context::state::{BodyInferenceWithFacts, BodyLoweringFacts};
use vlie_salsa::{Db, Language};
use vlie_type_model::{PrimitiveType, Type};

use crate::type_records_harness::{
    kotlin_nominal, record_at, records, records_at, with_body_facts, with_body_hooks,
};

#[test]
fn inferred_declaration_records_use_the_written_name_but_explicit_types_are_omitted() {
    let inferred = "fun f(): Int { val local = 17; return local }";
    let explicit = "fun f(): Int { val local: Int = 17; return local }";
    let observed = records(Language::Kotlin, inferred);
    let declaration = record_at(&observed, inferred, "local", TypeRole::Declaration);
    assert_eq!(
        declaration.ty.shape,
        SemanticShape::Nominal {
            name: "kotlin.Int".into(),
            arguments: Vec::new(),
            outer: None
        }
    );
    let explicit_records = records(Language::Kotlin, explicit);
    assert!(
        explicit_records
            .iter()
            .all(|record| record.role != TypeRole::Declaration)
    );
}

#[test]
fn local_function_declaration_and_discarded_lambda_emit_real_source_records() {
    let text = "fun f(): Int { fun local() = 17\n    selected { 18 }\n    return 19 }";
    let observed = records(Language::Kotlin, text);
    let local = record_at(&observed, text, "local", TypeRole::Declaration);
    assert!(
        matches!(&local.ty.shape, SemanticShape::Nominal { name, .. } if name == "kotlin.Long")
    );
    assert!(!observed.iter().any(|r| r.role == TypeRole::Expression
        && matches!(&r.ty.shape, SemanticShape::Function { .. })
        && r.range.start.line == 1));
    let tail = records_at(&observed, text, "18", TypeRole::Expression);
    let mut value_types: Vec<_> = tail.iter().map(|record| record.ty.clone()).collect();
    value_types.sort();
    let mut expected = vec![
        kotlin_nominal("kotlin.Int", &[]),
        kotlin_nominal("kotlin.Unit", &[]),
    ];
    expected.sort();
    assert_eq!(
        value_types, expected,
        "the raw and converted values share the written tail span"
    );
}

#[test]
fn kotlin_local_function_with_explicit_return_type_omits_declaration_record() {
    let text = "fun f(): Int { fun local(): Int = 17\n    return 19 }";
    let observed = records(Language::Kotlin, text);
    assert!(
        observed
            .iter()
            .all(|record| record.role != TypeRole::Declaration),
        "explicit local function return type must not emit a Declaration record: {observed:?}"
    );
    assert!(!observed.iter().any(|r| r.role == TypeRole::Expression
        && matches!(&r.ty.shape, SemanticShape::Function { .. })));
}

#[test]
fn java_var_locals_and_lambda_parameters_emit_declarations_while_explicit_types_do_not() {
    let inferred = "interface F { long apply(int a); }\n\
                    class A { F f() { var local = 17; F g = (var x) -> local; return g; } }";
    let observed = records(Language::Java, inferred);
    assert_eq!(
        record_at(&observed, inferred, "local", TypeRole::Declaration)
            .ty
            .shape,
        SemanticShape::Primitive { name: "int".into() }
    );
    assert_eq!(
        record_at(&observed, inferred, "x", TypeRole::Declaration)
            .ty
            .shape,
        SemanticShape::Primitive { name: "int".into() }
    );

    let explicit = "interface F { long apply(int a); }\n\
                    class A { F f() { int local = 17; F g = (int x) -> local; return g; } }";
    let explicit_records = records(Language::Java, explicit);
    assert!(
        explicit_records
            .iter()
            .all(|record| record.role != TypeRole::Declaration),
        "explicit local and lambda parameter types must not emit Declaration records"
    );
}

#[test]
fn kotlin_destructuring_and_wildcard_bindings_emit_only_named_declarations() {
    fn destructuring_bindings<'db>(
        db: &'db dyn Db,
        function: FunctionLoc<'db>,
    ) -> BodyInferenceWithFacts<'db> {
        let body = &vlie_hir_queries::function_body(db, function).body;
        let int = Type::new_primitive(db, PrimitiveType::Int);
        let long = Type::new_primitive(db, PrimitiveType::Long);
        let bindings = SparseMap::from_entries(
            body.bindings
                .iter()
                .filter_map(|(id, binding)| match binding.name.as_str() {
                    "first" => Some((id, int)),
                    "second" => Some((id, long)),
                    _ => None,
                })
                .collect(),
        );
        BodyInferenceWithFacts {
            result: Arc::new(InferenceResult::new(
                ExprTypeMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                bindings,
                Vec::new(),
                InferenceExtras::default(),
            )),
            facts: Arc::new(BodyLoweringFacts::empty()),
        }
    }

    with_body_facts(destructuring_bindings, || {
        let text = "fun f(p: Any): Int { val (first, _, second) = p; return 0 }";
        let observed = records(Language::Kotlin, text);
        assert_eq!(
            record_at(&observed, text, "first", TypeRole::Declaration).ty,
            kotlin_nominal("kotlin.Int", &[])
        );
        assert_eq!(
            record_at(&observed, text, "second", TypeRole::Declaration).ty,
            kotlin_nominal("kotlin.Long", &[])
        );
        assert_eq!(
            observed
                .iter()
                .filter(|record| record.role == TypeRole::Declaration)
                .count(),
            2
        );
    });
}

#[test]
fn kotlin_inferred_top_level_member_and_inner_class_declarations_use_body_hooks() {
    fn inferred_fn_return<'db>(db: &'db dyn Db, _func: FunctionLoc<'db>) -> Option<Type<'db>> {
        Some(Type::new_primitive(db, PrimitiveType::Long))
    }
    fn inferred_prop_type<'db>(db: &'db dyn Db, _func: FunctionLoc<'db>) -> Option<Type<'db>> {
        Some(Type::new_primitive(db, PrimitiveType::Int))
    }

    with_body_hooks(
        Some(inferred_fn_return),
        Some(inferred_prop_type),
        || {
            let text = "val topProp = 17\n\
                        fun exprFn() = 17\n\
                        fun blockFn() { 17 }\n\
                        class Host {\n\
                            val memberProp = 18\n\
                            fun make() = object {\n\
                                fun innerExpr() = 19\n\
                                fun innerBlock() { 20 }\n\
                            }\n\
                        }";
            let observed = records(Language::Kotlin, text);
            assert_eq!(
                record_at(&observed, text, "topProp", TypeRole::Declaration).ty,
                kotlin_nominal("kotlin.Int", &[])
            );
            assert_eq!(
                record_at(&observed, text, "memberProp", TypeRole::Declaration).ty,
                kotlin_nominal("kotlin.Int", &[])
            );
            assert_eq!(
                record_at(&observed, text, "exprFn", TypeRole::Declaration).ty,
                kotlin_nominal("kotlin.Long", &[])
            );
            assert_eq!(
                record_at(&observed, text, "blockFn", TypeRole::Declaration).ty,
                kotlin_nominal("kotlin.Unit", &[])
            );
            assert_eq!(
                record_at(&observed, text, "innerExpr", TypeRole::Declaration).ty,
                kotlin_nominal("kotlin.Long", &[])
            );
            assert_eq!(
                record_at(&observed, text, "innerBlock", TypeRole::Declaration).ty,
                kotlin_nominal("kotlin.Unit", &[])
            );
        },
    );
}

#[test]
fn java_annotation_default_bodies_emit_expression_records() {
    let text = "@interface Marker { int value() default 17; }";
    let observed = records(Language::Java, text);
    assert_eq!(
        record_at(&observed, text, "17", TypeRole::Expression)
            .ty
            .shape,
        SemanticShape::Primitive { name: "int".into() }
    );
    assert_eq!(
        record_at(&observed, text, "17", TypeRole::Expected)
            .ty
            .shape,
        SemanticShape::Primitive {
            name: "long".into()
        }
    );
}

#[test]
fn kotlin_discarded_block_lambda_emits_only_unit_and_function_block_suppresses_expected() {
    fn block_body_facts<'db>(
        db: &'db dyn Db,
        function: FunctionLoc<'db>,
    ) -> BodyInferenceWithFacts<'db> {
        let body = &vlie_hir_queries::function_body(db, function).body;
        let int = Type::new_primitive(db, PrimitiveType::Int);
        let long = Type::new_primitive(db, PrimitiveType::Long);
        let mut discarded = Vec::new();
        let mut assignment_targets = Vec::new();
        let slots = body
            .exprs
            .iter()
            .map(|(id, expr)| {
                if body.body_expr == Some(id) {
                    assignment_targets.push((id, long));
                }
                if let Expr::Lambda { .. } = expr {
                    discarded.push(id);
                }
                Some(int)
            })
            .collect();
        let mut facts = BodyLoweringFacts::empty();
        facts.assignment_targets = SparseMap::from_entries(assignment_targets);
        BodyInferenceWithFacts {
            result: Arc::new(InferenceResult::new(
                ExprTypeMap::from_slots(slots),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                Vec::new(),
                InferenceExtras {
                    discarded_lambda_values: SparseSet::from_keys(discarded),
                    ..InferenceExtras::default()
                },
            )),
            facts: Arc::new(facts),
        }
    }

    with_body_facts(block_body_facts, || {
        let text = "fun f(): Int { val block = { val a = 1; 18 }; return 19 }";
        let observed = records(Language::Kotlin, text);
        // The function's own block body must not publish an Expected record.
        let fn_body = "{ val block = { val a = 1; 18 }; return 19 }";
        assert!(
            records_at(&observed, text, fn_body, TypeRole::Expected).is_empty(),
            "Kotlin function block body must suppress Expected role"
        );
        // A discarded block-body lambda suppresses its raw Block expression and
        // publishes only the converted Unit observation at the block span.
        let lambda_body = "val a = 1; 18";
        let lambda_records = records_at(&observed, text, lambda_body, TypeRole::Expression);
        assert_eq!(lambda_records.len(), 1, "{lambda_records:?}");
        assert_eq!(lambda_records[0].ty, kotlin_nominal("kotlin.Unit", &[]));
    });
}
