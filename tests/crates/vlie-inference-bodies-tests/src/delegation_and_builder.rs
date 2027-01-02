// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Delegated constructor and builder inference through public body queries.

use vlie_declaration_index::{ClassViewKey, resolve_type_id_in_view};
use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::{DefKind, Expr, FunctionLoc, file_functions, function_body};
use vlie_inference_bodies::inference;
use vlie_salsa::WellKnownType;
use vlie_test_mocks::TestDb;
use vlie_type_model::TypeKind;

fn assert_delegation(source: &str, owner: &str, valid: bool) {
    let (mut fixture, file) = TestDb::single_kotlin(source);
    fixture.seal_workspace();
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let expected_owner = resolve_type_id_in_view(db, view, "", owner).unwrap();
    let mut checked = 0;
    for function in file_functions(db, file) {
        let body = function_body(db, function);
        for (call, expr) in body.body.exprs.iter() {
            let Expr::Call { args, .. } = expr else {
                continue;
            };
            if body.body.delegated_class(call).is_none() {
                continue;
            }
            let [literal, spread] = args.as_ref() else {
                continue;
            };
            let Expr::Spread(array) = body.body.exprs[*spread] else {
                panic!("expected spread argument")
            };
            checked += 1;
            let result = inference(db, function);
            let selected = result.delegated_constructor(call);
            if valid {
                let selected = selected.expect("valid delegated call must select a constructor");
                assert!(
                    matches!(selected.kind, DefKind::Constructor(member) if member.owner == expected_owner)
                );
                assert!(
                    result
                        .contextual_integer_type(*literal)
                        .is_some_and(|ty| ty.is_bare(db, WellKnownType::KotlinLong))
                );
                assert!(
                    result
                        .expr_types
                        .get(array)
                        .unwrap()
                        .is_bare(db, WellKnownType::KotlinIntArray)
                );
                assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
            } else {
                assert!(
                    result
                        .expr_types
                        .get(array)
                        .unwrap()
                        .is_bare(db, WellKnownType::KotlinLongArray)
                );
                assert!(
                    selected.is_none(),
                    "incompatible spread must not select a constructor"
                );
            }
        }
    }
    assert_eq!(
        checked, 1,
        "one written delegated call with its two arguments"
    );
}

#[test]
fn kotlin_super_delegation_maps_spread_and_contextual_integer_argument() {
    for (array, valid) in [("IntArray", true), ("LongArray", false)] {
        assert_delegation(
            &format!(
                "open class Parent(seed: Long, vararg values: Int)\n\
             class Child : Parent {{ constructor(values: {array}) : super(1, *values) }}"
            ),
            "Parent",
            valid,
        );
    }
}

#[test]
fn kotlin_this_delegation_maps_spread_and_contextual_integer_argument() {
    for (array, valid) in [("IntArray", true), ("LongArray", false)] {
        assert_delegation(
            &format!(
                "class Own(seed: Long, vararg values: Int) {{ constructor(values: {array}) : this(1, *values) }}"
            ),
            "Own",
            valid,
        );
    }
}

#[test]
fn builder_inference_solves_receiver_variables_through_source_typealias() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Value { fun tag(): Int = 1 }
         interface Sink<T> { fun put(value: T); fun get(): T }
         typealias Builder<T> = Sink<T>
         fun <T> build(action: Builder<T>.() -> Unit): T = TODO()
         fun use() { val result = build { put(Value()); get().tag() }; result.tag() }
         fun empty() { build {} }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let use_fn = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(4), 0);
    let body = function_body(db, use_fn);
    let result = inference(db, use_fn);
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let value = resolve_type_id_in_view(db, view, "", "Value").unwrap();
    let build = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == "build")
                .then_some(id)
        })
        .unwrap();
    assert!(
        matches!(result.expr_types.get(build).unwrap().kind(db), TypeKind::Applied { base, .. } if *base == value)
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let tags: Vec<_> = body
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == "tag")
                .then_some(id)
        })
        .collect();
    assert_eq!(tags.len(), 2);
    for call in tags {
        assert!(
            matches!(result.call_resolutions.get(call).unwrap().kind, DefKind::Function(member) if member.owner == value)
        );
    }
    let empty = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(5), 0);
    assert!(
        inference(db, empty)
            .diagnostics
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::KNoInformationForTypeParameter)
    );
}

#[test]
fn builder_inference_solves_variables_in_flexible_java_array_types() {
    let mut fixture = TestDb::new();
    // The modeled Array fallback has an Error-origin classifier without a
    // standard library. Declare its source counterpart so the test can
    // distinguish an unresolved classifier from an unsolved element type.
    fixture.add_kotlin("package kotlin\nclass Array<T>");
    fixture.add_java("package java.lang; public class Object {}");
    fixture.add_java("package p; public interface Bag<T> { T[] values(); void push(T value); }");
    let (file, _) = fixture.add_kotlin(
        "import p.Bag
         class Value { fun tag(): Int = 1 }
         fun consume(value: Value) {}
         fun <T> collect(action: Bag<T>.() -> Unit): T = TODO()
         fun use() { val result = collect { consume(values()[0]); push(Value()) }; result.tag() }
         fun fixed(bag: Bag<Value>) { bag.values() }",
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let use_fn = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(3), 0);
    let body = function_body(db, use_fn);
    let result = inference(db, use_fn);
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let value = resolve_type_id_in_view(db, view, "", "Value").unwrap();
    let call_named = |name| {
        body.body
            .exprs
            .iter()
            .find_map(|(id, expr)| {
                matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == name)
                    .then_some(id)
            })
            .unwrap()
    };
    let collect = call_named("collect");
    let values = call_named("values");
    let tag = call_named("tag");
    assert!(
        matches!(result.expr_types.get(collect).unwrap().kind(db), TypeKind::Applied { base, .. } if *base == value)
    );
    let fixed_fn = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(4), 0);
    let fixed_body = function_body(db, fixed_fn);
    let fixed_values = fixed_body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| {
            matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == "values")
                .then_some(id)
        })
        .unwrap();
    let fixed_result = inference(db, fixed_fn);
    let fixed_flexible = fixed_result.expr_types.get(fixed_values).unwrap();
    let printer = vlie_inference_bodies::TypePrinter::new(db).with_kotlin_style(true);
    assert!(matches!(fixed_flexible.kind(db), TypeKind::Flexible { .. }));
    assert!(
        !fixed_flexible.has_error(db),
        "fixed receiver array: {}",
        printer.display_type(fixed_flexible)
    );
    let flexible = result.expr_types.get(values).unwrap();
    assert!(matches!(flexible.kind(db), TypeKind::Flexible { .. }));
    assert!(
        !flexible.has_error(db),
        "builder receiver array: {}; fixed receiver array: {}; diagnostics: {:?}",
        printer.display_type(flexible),
        printer.display_type(fixed_flexible),
        result.diagnostics
    );
    assert!(!flexible.has_infer_var(db));
    for array in [fixed_flexible, flexible] {
        let TypeKind::Flexible { lower, upper } = array.kind(db) else {
            panic!("expected flexible array")
        };
        for bound in [*lower, *upper] {
            let element = vlie_type_views::kotlin_view::array_element(db, view, bound).unwrap();
            assert!(
                matches!(element.kind(db), TypeKind::Applied { base, .. } if *base == value),
                "expected Value element, got {}",
                printer.display_type(element)
            );
        }
    }
    assert!(
        matches!(result.call_resolutions.get(tag).unwrap().kind, DefKind::Function(member) if member.owner == value)
    );
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
}
