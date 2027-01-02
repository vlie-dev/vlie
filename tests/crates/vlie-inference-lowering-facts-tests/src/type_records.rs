// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Core expression, coordinate, literal folding, parentheses, and spread type records.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};

use vlie_core::type_record::{SemanticShape, TypeNullability, TypeRole};
use vlie_hir_queries::{
    Expr, ExprTypeMap, FunctionLoc, InferenceExtras, InferenceResult, LiteralKind, SparseMap,
};
use vlie_inference_context::state::{BodyInferenceWithFacts, BodyLoweringFacts};
use vlie_inference_lowering_facts::type_records::collect_file;
use vlie_salsa::{Db, DeclOrigin, FqName, Language, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};

use crate::type_records_harness::{record_at, records, records_at, with_body_facts};

#[test]
fn java_parenthesized_values_keep_each_written_span_and_outer_expected_type() {
    let text = "class A { int f() { return (( /* comment */ 17 )); } }";
    let result = records(Language::Java, text);
    for spelling in ["17", "( /* comment */ 17 )", "(( /* comment */ 17 ))"] {
        let record = record_at(&result, text, spelling, TypeRole::Expression);
        assert_eq!(
            record.ty.shape,
            SemanticShape::Primitive { name: "int".into() }
        );
        assert_eq!(record.range.file, "example");
    }
    let expected = record_at(&result, text, "(( /* comment */ 17 ))", TypeRole::Expected);
    assert_eq!(
        expected.ty.shape,
        SemanticShape::Primitive {
            name: "long".into()
        }
    );
    assert_eq!(
        result
            .iter()
            .filter(|record| record.role == TypeRole::Expression)
            .count(),
        3
    );
}

#[test]
fn java_null_is_nullable_bottom_and_coordinates_count_utf16() {
    let text = "class A { Object f() { /* 🧪 */ return null; } }";
    let result = records(Language::Java, text);
    let record = record_at(&result, text, "null", TypeRole::Expression);
    assert_eq!(record.ty.shape, SemanticShape::Bottom);
    assert_eq!(record.ty.nullability, TypeNullability::Nullable);
    assert_eq!(result.len(), 1);
}

#[test]
fn kotlin_signed_integer_has_one_expression_observation() {
    let text = "fun f(): Int = -17";
    let result = records(Language::Kotlin, text);
    let record = record_at(&result, text, "-17", TypeRole::Expression);
    assert_eq!(
        record.ty.shape,
        SemanticShape::Nominal {
            name: "kotlin.Int".into(),
            arguments: Vec::new(),
            outer: None
        }
    );
    assert_eq!(record.ty.nullability, TypeNullability::NotNull);
    assert_eq!(
        result
            .iter()
            .filter(|record| record.role == TypeRole::Expression)
            .count(),
        1
    );
}

#[test]
fn kotlin_unary_plus_nested_signs_and_non_int_operands_follow_folding_rules() {
    for spelling in ["+17", "- -17", "+-17"] {
        let text = format!("fun f(): Int = {spelling}");
        let result = records(Language::Kotlin, &text);
        record_at(&result, &text, spelling, TypeRole::Expression);
        assert_eq!(
            result
                .iter()
                .filter(|record| record.role == TypeRole::Expression)
                .count(),
            1,
            "{spelling}"
        );
    }
    let long_neg = "fun f(): Long = -17L";
    let long_result = records(Language::Kotlin, long_neg);
    record_at(&long_result, long_neg, "-17L", TypeRole::Expression);
    record_at(&long_result, long_neg, "17L", TypeRole::Expression);

    let local_neg = "fun f(): Int = -arrayValue";
    let local_result = records(Language::Kotlin, local_neg);
    record_at(
        &local_result,
        local_neg,
        "-arrayValue",
        TypeRole::Expression,
    );
    record_at(&local_result, local_neg, "arrayValue", TypeRole::Expression);
}

#[test]
fn declaration_without_body_emits_no_type_records() {
    assert!(records(Language::Java, "interface A { int f(); }").is_empty());
}

#[test]
fn kotlin_string_concatenation_keeps_leaves_and_only_the_outer_join() {
    let text = "fun f(): String = \"a\" + \"b\" + \"c\"";
    let result = records(Language::Kotlin, text);
    for spelling in ["\"a\"", "\"b\"", "\"c\"", "\"a\" + \"b\" + \"c\""] {
        record_at(&result, text, spelling, TypeRole::Expression);
    }
    assert_eq!(
        result
            .iter()
            .filter(|record| record.role == TypeRole::Expression)
            .count(),
        4
    );
}

#[test]
fn kotlin_string_template_concatenation_folds_and_suppresses_intermediate_expected_targets() {
    fn concat_with_arg_targets<'db>(
        db: &'db dyn Db,
        function: FunctionLoc<'db>,
    ) -> BodyInferenceWithFacts<'db> {
        let body = &vlie_hir_queries::function_body(db, function).body;
        let string = Type::new(
            db,
            TypeKind::Applied {
                base: TypeId::new(
                    db,
                    DeclOrigin::Error,
                    FqName::from_segments("kotlin", &["String"]),
                ),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let int = Type::new_primitive(db, PrimitiveType::Int);
        let mut arg_targets = Vec::new();
        let slots = body
            .exprs
            .iter()
            .map(|(_, expr)| {
                if let Expr::BinaryOp { lhs, rhs, .. } = expr {
                    arg_targets.push((*lhs, string));
                    arg_targets.push((*rhs, string));
                }
                Some(match expr {
                    Expr::Literal(lit) if matches!(lit.kind, LiteralKind::Int(_)) => int,
                    _ => string,
                })
            })
            .collect();
        arg_targets.sort_by_key(|(id, _)| id.into_raw().into_u32());
        let mut facts = BodyLoweringFacts::empty();
        facts.argument_targets = arg_targets.into_boxed_slice();
        BodyInferenceWithFacts {
            result: Arc::new(InferenceResult::new(
                ExprTypeMap::from_slots(slots),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                SparseMap::empty(),
                Vec::new(),
                InferenceExtras::default(),
            )),
            facts: Arc::new(facts),
        }
    }

    with_body_facts(concat_with_arg_targets, || {
        let folded = "fun f(x: Int): String = \"a$x\" + \"b\" + \"c\"";
        let result = records(Language::Kotlin, folded);
        record_at(
            &result,
            folded,
            "\"a$x\" + \"b\" + \"c\"",
            TypeRole::Expression,
        );
        assert!(
            records_at(&result, folded, "\"a$x\" + \"b\"", TypeRole::Expression).is_empty(),
            "intermediate folded plus must not emit an expression record"
        );
        assert!(
            records_at(&result, folded, "\"b\"", TypeRole::Expected).is_empty(),
            "folded concatenation operands must suppress argument-target expected records"
        );

        let mixed = "fun f(): String = \"a\" + 17";
        let mixed_result = records(Language::Kotlin, mixed);
        record_at(&mixed_result, mixed, "\"a\" + 17", TypeRole::Expression);
        record_at(&mixed_result, mixed, "17", TypeRole::Expected);
    });
}

#[test]
fn java_negative_decimal_is_folded_but_hexadecimal_keeps_operand() {
    let decimal = "class A { int f() { return -17; } }";
    let hexadecimal = "class A { int f() { return -0x11; } }";
    let decimal_records = records(Language::Java, decimal);
    let hex_records = records(Language::Java, hexadecimal);
    record_at(&decimal_records, decimal, "-17", TypeRole::Expression);
    record_at(&hex_records, hexadecimal, "-0x11", TypeRole::Expression);
    record_at(&hex_records, hexadecimal, "0x11", TypeRole::Expression);
    assert_eq!(
        decimal_records
            .iter()
            .filter(|record| record.role == TypeRole::Expression)
            .count(),
        1
    );
    assert_eq!(
        hex_records
            .iter()
            .filter(|record| record.role == TypeRole::Expression)
            .count(),
        2
    );
}

#[test]
fn java_decimal_long_negation_folds_while_zero_and_unary_plus_keep_operands() {
    let long_neg = "class A { long f() { return -17L; } }";
    let long_records = records(Language::Java, long_neg);
    record_at(&long_records, long_neg, "-17L", TypeRole::Expression);
    assert_eq!(
        long_records
            .iter()
            .filter(|record| record.role == TypeRole::Expression)
            .count(),
        1
    );

    for (spelling, child) in [("-0", "0"), ("+17", "17")] {
        let text = format!("class A {{ int f() {{ return {spelling}; }} }}");
        let observed = records(Language::Java, &text);
        record_at(&observed, &text, spelling, TypeRole::Expression);
        record_at(&observed, &text, child, TypeRole::Expression);
        assert_eq!(
            observed
                .iter()
                .filter(|record| record.role == TypeRole::Expression)
                .count(),
            2,
            "{spelling}"
        );
    }
}

#[test]
fn java_array_creation_suppresses_nested_initializer_but_retains_elements() {
    let text = "class A { int[] value = new int[] { 17, 18 }; }";
    let observed = records(Language::Java, text);
    let array = record_at(
        &observed,
        text,
        "new int[] { 17, 18 }",
        TypeRole::Expression,
    );
    assert!(matches!(array.ty.shape, SemanticShape::Array { .. }));
    for spelling in ["17", "18"] {
        record_at(&observed, text, spelling, TypeRole::Expression);
    }
    assert_eq!(
        observed
            .iter()
            .filter(|record| record.role == TypeRole::Expression)
            .count(),
        3
    );
}

#[test]
fn kotlin_spread_records_context_on_operand_without_generated_wrapper() {
    let text = "fun f(): Int { spreadCall(*arrayValue); return 17 }";
    let observed = records(Language::Kotlin, text);
    let operand = record_at(&observed, text, "arrayValue", TypeRole::Expected);
    assert!(
        matches!(&operand.ty.shape, SemanticShape::Nominal { name, .. } if name == "kotlin.IntArray")
    );
    record_at(&observed, text, "arrayValue", TypeRole::Expression);
    let star = text.find('*').unwrap() as u32 + 1;
    assert!(
        !observed
            .iter()
            .any(|r| r.role == TypeRole::Expression && r.range.start.column == star)
    );
}

#[test]
fn java_control_condition_parentheses_and_ternary_values_keep_distinct_source_roles() {
    let statement = "class A { int f() { if (true) return 17; return 18; } }";
    let observed = records(Language::Java, statement);
    for spelling in ["true", "(true)"] {
        assert_eq!(
            record_at(&observed, statement, spelling, TypeRole::Expression)
                .ty
                .shape,
            SemanticShape::Primitive {
                name: "boolean".into()
            }
        );
    }
    assert!(
        records_at(
            &observed,
            statement,
            "if (true) return 17;",
            TypeRole::Expression
        )
        .is_empty()
    );
    assert_eq!(
        observed
            .iter()
            .filter(|r| r.role == TypeRole::Expression)
            .count(),
        4
    );

    let controls = "class A { void f() { while (true) { break; } switch (17) { default: break; } synchronized (null) {} } }";
    let observed = records(Language::Java, controls);
    for spelling in ["(true)", "(17)", "(null)"] {
        record_at(&observed, controls, spelling, TypeRole::Expression);
    }

    let ternary = "class A { int f() { return true ? 17 : 18; } }";
    let observed = records(Language::Java, ternary);
    assert_eq!(
        record_at(&observed, ternary, "true ? 17 : 18", TypeRole::Expression)
            .ty
            .shape,
        SemanticShape::Primitive { name: "int".into() }
    );
    assert_eq!(
        observed
            .iter()
            .filter(|r| r.role == TypeRole::Expression)
            .count(),
        4
    );
}

#[test]
fn java_missing_statement_children_do_not_publish_statement_types() {
    for (text, statement, literal, expected) in [
        (
            "class A { void f() { for (int i = 0; i < 10 : i++) {} } }",
            "for (int i = 0; i < 10",
            "10",
            "int",
        ),
        (
            "class A { void f() { while (true) } }",
            "while (true)",
            "true",
            "boolean",
        ),
    ] {
        let observed = records(Language::Java, text);
        assert!(
            records_at(&observed, text, statement, TypeRole::Expression).is_empty(),
            "statement has an expression type: {statement}"
        );
        assert_eq!(
            record_at(&observed, text, literal, TypeRole::Expression)
                .ty
                .shape,
            SemanticShape::Primitive {
                name: expected.into()
            },
            "source: {text}"
        );
    }
}

#[test]
fn java_local_declarations_do_not_publish_expression_types() {
    for declaration in ["@interface Marker {}", "class Local {}"] {
        let text = format!("class A {{ void f() {{ {declaration} int value = 17; }} }}");
        let observed = records(Language::Java, &text);
        assert!(
            records_at(&observed, &text, declaration, TypeRole::Expression).is_empty(),
            "declaration has an expression type: {declaration}"
        );
        assert_eq!(
            record_at(&observed, &text, "17", TypeRole::Expression)
                .ty
                .shape,
            SemanticShape::Primitive { name: "int".into() },
            "source: {text}"
        );
    }
}

#[test]
fn java_negation_preserves_parenthesized_and_octal_operands() {
    for (spelling, child) in [("-017", "017"), ("-(17)", "(17)")] {
        let text = format!("class A {{ int f() {{ return {spelling}; }} }}");
        let observed = records(Language::Java, &text);
        record_at(&observed, &text, spelling, TypeRole::Expression);
        record_at(&observed, &text, child, TypeRole::Expression);
        assert_eq!(
            observed
                .iter()
                .filter(|r| r.role == TypeRole::Expression)
                .count(),
            if child.starts_with('(') { 3 } else { 2 }
        );
    }
}

#[test]
fn collect_file_unwinds_on_salsa_cancellation_between_bodies() {
    thread_local! {
        static ENTERED: Cell<Option<Arc<Barrier>>> = const { Cell::new(None) };
        static CANCEL_FLAG_SET: Cell<Option<Arc<Barrier>>> = const { Cell::new(None) };
        static VISITED: Cell<Option<Arc<AtomicUsize>>> = const { Cell::new(None) };
    }

    fn cancel_after_first_body<'db>(
        _db: &'db dyn Db,
        _function: FunctionLoc<'db>,
    ) -> BodyInferenceWithFacts<'db> {
        let count = VISITED.with(|cell| {
            let counter = cell.take().expect("visited counter");
            let prev = counter.fetch_add(1, Ordering::AcqRel);
            cell.set(Some(counter));
            prev
        });
        if count == 0 {
            if let Some(entered) = ENTERED.with(Cell::take) {
                entered.wait();
            }
            if let Some(flag_set) = CANCEL_FLAG_SET.with(Cell::take) {
                flag_set.wait();
            }
        }
        BodyInferenceWithFacts {
            result: Arc::new(InferenceResult::empty()),
            facts: Arc::new(BodyLoweringFacts::empty()),
        }
    }

    let entered = Arc::new(Barrier::new(2));
    let cancel_flag_set = Arc::new(Barrier::new(2));
    let cancel_hook = Arc::clone(&cancel_flag_set);
    let armed = Arc::new(AtomicBool::new(false));
    let armed_hook = Arc::clone(&armed);
    let cancel_signaled = Arc::new(AtomicBool::new(false));
    let cancel_signaled_hook = Arc::clone(&cancel_signaled);

    let text = "class A { int first() { return 1; } int second() { return 2; } }";
    let mut fixture = TestDb::with_event_hook(move |event| {
        if armed_hook.load(Ordering::Acquire)
            && matches!(event.kind, salsa::EventKind::DidSetCancellationFlag)
            && !cancel_signaled_hook.swap(true, Ordering::AcqRel)
        {
            cancel_hook.wait();
        }
    });
    let (source, _) = fixture.add_java(text);
    fixture.seal_workspace();
    armed.store(true, Ordering::Release);

    let snapshot = fixture.db().clone();
    let visited = Arc::new(AtomicUsize::new(0));
    let entered_worker = Arc::clone(&entered);
    let flag_set_worker = Arc::clone(&cancel_flag_set);
    let visited_worker = Arc::clone(&visited);

    let worker = std::thread::spawn(move || {
        ENTERED.set(Some(entered_worker));
        CANCEL_FLAG_SET.set(Some(flag_set_worker));
        VISITED.set(Some(visited_worker));
        let result = with_body_facts(cancel_after_first_body, || {
            // SAFETY (AssertUnwindSafe): `snapshot` is dropped immediately on
            // unwind and never observed after `catch`.
            vlie_salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                collect_file(&snapshot, source, "example".into(), text)
            }))
        });
        ENTERED.set(None);
        CANCEL_FLAG_SET.set(None);
        VISITED.set(None);
        drop(snapshot);
        result
    });

    // Wait until body 1 is active inside `collect_file`, then mutate the file
    // on the owner thread. `DidSetCancellationFlag` releases the worker
    // deterministically before body 1 returns so the loop's cancellation
    // checkpoint unwinds before visiting body 2.
    entered.wait();
    fixture.set_file_text(source, "class A {}");

    let outcome = worker.join().expect("worker finished");
    assert!(
        matches!(outcome, Err(vlie_salsa::Cancelled::PendingWrite)),
        "expected Cancelled::PendingWrite from collect_file, got {outcome:?}"
    );
    assert_eq!(
        visited.load(Ordering::Acquire),
        1,
        "cancellation between bodies must unwind before visiting the second body"
    );
}

#[test]
fn collect_file_recomputes_updated_spans_and_types_after_source_edit() {
    let initial = "class A { int f() { return 17; } }";
    let (mut fixture, source) = TestDb::single_java(initial);
    fixture.seal_workspace();

    let before = collect_file(fixture.db(), source, "example".into(), initial);
    assert_eq!(
        record_at(&before, initial, "17", TypeRole::Expression)
            .ty
            .shape,
        SemanticShape::Primitive { name: "int".into() }
    );
    assert_eq!(
        record_at(&before, initial, "17", TypeRole::Expected)
            .ty
            .shape,
        SemanticShape::Primitive {
            name: "long".into()
        }
    );

    let edited = "class A { long f() { return 99L; } }";
    fixture.set_file_text(source, edited);
    let after = collect_file(fixture.db(), source, "example".into(), edited);
    assert_eq!(
        record_at(&after, edited, "99L", TypeRole::Expression)
            .ty
            .shape,
        SemanticShape::Primitive {
            name: "long".into()
        }
    );
    assert!(
        records_at(&after, edited, "99L", TypeRole::Expected).is_empty(),
        "edited long literal must not retain stale int expected target"
    );
}
