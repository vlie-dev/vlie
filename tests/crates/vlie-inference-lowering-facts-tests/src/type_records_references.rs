// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Callable-reference, property-reference, and Kotlin assignment semantic type records.

use vlie_core::type_record::{SemanticShape, SemanticType, TypeNullability, TypeRole};
use vlie_salsa::Language;

use crate::type_records_harness::{
    kotlin_nominal, kotlin_reflection_records, record_at, records, records_at,
};

#[test]
fn callable_reference_records_keep_natural_reflective_and_contextual_function_types() {
    let int = kotlin_nominal("kotlin.Int", &[]);
    let long = kotlin_nominal("kotlin.Long", &[]);
    for (spelling, class, arguments, receiver, params, suspend) in [
        (
            "::plain",
            "kotlin.reflect.KFunction1",
            vec![int.clone(), long.clone()],
            None,
            vec![int.clone()],
            false,
        ),
        (
            "Box::suspending",
            "kotlin.reflect.KSuspendFunction2",
            vec![int.clone(), long.clone(), long.clone()],
            Some(int),
            vec![long.clone()],
            true,
        ),
    ] {
        let text = format!("fun f(): Any = {spelling}");
        let observed = kotlin_reflection_records(&text);
        let expression = record_at(&observed, &text, spelling, TypeRole::Expression);
        let expected = record_at(&observed, &text, spelling, TypeRole::Expected);
        assert_eq!(expression.ty, kotlin_nominal(class, &arguments));
        assert_eq!(
            expected.ty,
            SemanticType::new(
                SemanticShape::Function {
                    parameters: params,
                    result: Box::new(long.clone()),
                    receiver: receiver.map(Box::new),
                    suspend,
                },
                TypeNullability::NotNull
            )
        );
    }
}

#[test]
fn property_reference_records_distinguish_mutability_and_bound_receiver_arity() {
    let int = kotlin_nominal("kotlin.Int", &[]);
    let long = kotlin_nominal("kotlin.Long", &[]);
    for (spelling, class, arguments, receiver, parameters) in [
        (
            "value::boundVal",
            "kotlin.reflect.KProperty0",
            vec![long.clone()],
            None,
            vec![],
        ),
        (
            "value::boundVar",
            "kotlin.reflect.KMutableProperty0",
            vec![long.clone()],
            None,
            vec![],
        ),
        (
            "Box::unboundVal",
            "kotlin.reflect.KProperty1",
            vec![int.clone(), long.clone()],
            None,
            vec![int.clone()],
        ),
        (
            "Box::unboundVar",
            "kotlin.reflect.KMutableProperty1",
            vec![int.clone(), long.clone()],
            Some(int),
            vec![],
        ),
    ] {
        let text = format!("fun f(): Any = {spelling}");
        let observed = kotlin_reflection_records(&text);
        assert_eq!(
            record_at(&observed, &text, spelling, TypeRole::Expression).ty,
            kotlin_nominal(class, &arguments)
        );
        assert_eq!(
            record_at(&observed, &text, spelling, TypeRole::Expected).ty,
            SemanticType::new(
                SemanticShape::Function {
                    parameters,
                    result: Box::new(long.clone()),
                    receiver: receiver.map(Box::new),
                    suspend: false,
                },
                TypeNullability::NotNull
            )
        );
    }
}

#[test]
fn adapted_and_unrecorded_references_keep_structural_types_and_unavailable_reflection_recovers() {
    let int = kotlin_nominal("kotlin.Int", &[]);
    let long = kotlin_nominal("kotlin.Long", &[]);
    for (spelling, receiver, parameters) in [
        ("::adapted", None, vec![int.clone()]),
        ("::adaptedProperty", None, vec![]),
        ("::unrecorded", None, vec![int.clone()]),
        ("Box::twoReceivers", Some(int), vec![long.clone()]),
    ] {
        let text = format!("fun f(): Any = {spelling}");
        let observed = kotlin_reflection_records(&text);
        let ty = SemanticType::new(
            SemanticShape::Function {
                parameters,
                result: Box::new(long.clone()),
                receiver: receiver.map(Box::new),
                suspend: false,
            },
            TypeNullability::NotNull,
        );
        assert_eq!(
            record_at(&observed, &text, spelling, TypeRole::Expression).ty,
            ty
        );
        assert_eq!(
            record_at(&observed, &text, spelling, TypeRole::Expected).ty,
            ty
        );
    }
    let text = "fun f(): Any = ::plain";
    let observed = records(Language::Kotlin, text);
    let expression = record_at(&observed, text, "::plain", TypeRole::Expression);
    assert_eq!(
        expression.ty,
        record_at(&observed, text, "::plain", TypeRole::Expected).ty
    );

    let text = "fun f(): Any = ::alreadyReflective";
    let observed = kotlin_reflection_records(text);
    assert_eq!(
        record_at(&observed, text, "::alreadyReflective", TypeRole::Expression).ty,
        kotlin_nominal("kotlin.reflect.KProperty", &[])
    );
}

#[test]
fn kotlin_assignments_suppress_generated_values_but_keep_indexed_set_and_assignment_operator() {
    let source = "fun f(): Int { var x = 1; x = 17; x += 18; return x }";
    let observed = records(Language::Kotlin, source);
    for spelling in ["x = 17", "x += 18"] {
        assert!(
            records_at(&observed, source, spelling, TypeRole::Expression).is_empty(),
            "{spelling}"
        );
        assert!(
            records_at(&observed, source, spelling, TypeRole::Signature).is_empty(),
            "{spelling}"
        );
    }
    for spelling in ["17", "18"] {
        assert_eq!(
            record_at(&observed, source, spelling, TypeRole::Expression).ty,
            kotlin_nominal("kotlin.Int", &[])
        );
    }
    let source = "fun f(): Int { arrayValue[17] = 18; return 19 }";
    let observed = records(Language::Kotlin, source);
    record_at(
        &observed,
        source,
        "arrayValue[17] = 18",
        TypeRole::Expression,
    );
    assert!(records_at(&observed, source, "arrayValue[17]", TypeRole::Expression).is_empty());
    record_at(&observed, source, "arrayValue", TypeRole::Expression);
    record_at(&observed, source, "17", TypeRole::Expression);
    record_at(&observed, source, "18", TypeRole::Expression);

    let source = "class Counter { operator fun plusAssign(n: Int) {} } fun f(operatorValue: Counter): Int { operatorValue += 17; return 0 }";
    let observed = records(Language::Kotlin, source);
    let operation = "operatorValue += 17";
    assert_eq!(
        record_at(&observed, source, operation, TypeRole::Expression).ty,
        kotlin_nominal("kotlin.Unit", &[])
    );
    let signature = record_at(&observed, source, operation, TypeRole::Signature);
    assert_eq!(
        signature.ty.shape,
        SemanticShape::Function {
            parameters: vec![kotlin_nominal("kotlin.Int", &[])],
            result: Box::new(kotlin_nominal("kotlin.Unit", &[])),
            receiver: None,
            suspend: false,
        }
    );
}

