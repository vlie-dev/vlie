// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn expected_callable_inputs_distinguish_receiver_and_suspend() {
    let (mut db, file) = TestDb::single_kotlin("fun use() {}");
    db.seal_workspace();
    let ctx = context(&db, file, 0);
    let int = ctx.value_type(PrimitiveType::Int);
    let bool_ty = ctx.value_type(PrimitiveType::Boolean);
    let unit = ctx.unit_type();
    let fn_ty = function(&ctx, Some(int), &[bool_ty], unit, true);
    let shared = Expected::CallbackInputs(Arc::new(CallbackInputs {
        receiver: Some(int),
        params: Box::new([bool_ty]),
        suspend: true,
    }));
    let exact = Expected::Type(InferTy::Resolved(fn_ty));
    for target in [shared, exact] {
        assert_eq!(
            callable_ref_mod::expected_callable_input_shape(&ctx, &target),
            Some((Some(int), vec![bool_ty], true))
        );
        assert_eq!(
            callable_ref_mod::expected_callable_inputs(&ctx, &target),
            Some((Some(int), vec![bool_ty]))
        );
    }
    for target in [
        Expected::Nothing,
        Expected::Unknown,
        Expected::Type(InferTy::IntLiteral),
        Expected::Type(InferTy::Resolved(int)),
    ] {
        assert_eq!(
            callable_ref_mod::expected_callable_input_shape(&ctx, &target),
            None
        );
    }
    assert_eq!(
        callable_ref_mod::callable_target_return(&ctx, fn_ty),
        Some(unit)
    );
    assert_eq!(callable_ref_mod::callable_target_return(&ctx, int), None);
}

#[test]
fn formal_lookup_only_repeats_variadic_tail() {
    let (mut db, file) = TestDb::single_kotlin("fun use() {}");
    db.seal_workspace();
    let ctx = context(&db, file, 0);
    let int = ctx.value_type(PrimitiveType::Int);
    let bool_ty = ctx.value_type(PrimitiveType::Boolean);
    let params = [int, bool_ty];
    assert_eq!(
        callable_ref_mod::formal_for_arg(&ctx, &params, false, 0),
        Some(int)
    );
    assert_eq!(
        callable_ref_mod::formal_for_arg(&ctx, &params, false, 1),
        Some(bool_ty)
    );
    assert_eq!(
        callable_ref_mod::formal_for_arg(&ctx, &params, false, 2),
        None
    );
    assert_eq!(
        callable_ref_mod::formal_for_arg(&ctx, &params, true, 0),
        Some(int)
    );
    assert_eq!(
        callable_ref_mod::formal_for_arg(&ctx, &params, true, 1),
        Some(bool_ty)
    );
    assert_eq!(
        callable_ref_mod::formal_for_arg(&ctx, &params, true, 3),
        Some(bool_ty)
    );
    assert_eq!(callable_ref_mod::formal_for_arg(&ctx, &[], true, 0), None);
}

#[test]
fn expected_callable_input_shape_handles_max_usize_function_arity() {
    let (mut db, file) = TestDb::single_kotlin("fun use() {}");
    db.seal_workspace();
    let ctx = context(&db, file, 0);
    let max_name = format!("Function{}", usize::MAX);
    for name in ["Function18446744073709551615", max_name.as_str()] {
        let base = TypeId::new(
            ctx.db,
            DeclOrigin::Bytecode,
            FqName::from_segments("kotlin", &[name]),
        );
        for args in [vec![], vec![TypeArg::Invariant(ctx.unit_type())]] {
            let ty = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base,
                    outer: None,
                    args: args.into_boxed_slice(),
                },
                Nullability::NotNull,
            );
            assert_eq!(
                callable_ref_mod::expected_callable_input_shape(
                    &ctx,
                    &Expected::Type(InferTy::Resolved(ty))
                ),
                None
            );
            assert_eq!(callable_ref_mod::callable_target_return(&ctx, ty), None);
        }
    }
}

#[test]
fn suspend_fun_interface_target_preserves_suspend_in_input_shape_and_reference() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Result\nfun interface Runner { suspend fun run(x: Int): Result }\nsuspend fun work(x: Int): Result = Result()\nfun use() { ::work }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let runner = nominal(&ctx, "Runner");
    let int = ctx.value_type(PrimitiveType::Int);
    let result = nominal(&ctx, "Result");
    assert_eq!(
        callable_ref_mod::expected_callable_input_shape(
            &ctx,
            &Expected::Type(InferTy::Resolved(runner))
        ),
        Some((None, vec![int], true))
    );
    assert_eq!(
        callable_ref_mod::callable_target_return(&ctx, runner),
        Some(result)
    );
    assert_eq!(fit(&ctx, "work", runner), CallableRefFit::Direct(runner));
    assert_eq!(
        typed_reference(&mut ctx, "work", runner),
        InferTy::Resolved(runner)
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_standalone_reference_preserves_reflection_and_extension_receiver() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin.reflect\ninterface KFunction0<R>\ninterface KFunction1<P,R>\ninterface KMutableProperty0<R>");
    let (file, _) = db.add_kotlin(
        r#"
class Value
fun plain(): Value = Value()
var variable: Value = Value()
fun Value.extend(): Value = this
fun <T> generic(x:T): T = x
fun use() { ::plain; ::variable; Value::extend; ::generic }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let value = nominal(&ctx, "Value");
    let owner = class(&ctx, "Value");
    seed_reference_receiver(&mut ctx, "extend", value, Some(owner));
    ctx.record_lowering_facts = true;
    for (name, family, property) in [
        ("plain", "KFunction0", None),
        ("variable", "KMutableProperty0", Some(true)),
    ] {
        let ty = reflection(&ctx, "kotlin.reflect", family, &[value]);
        assert_eq!(
            infer_reference(&mut ctx, name, Expected::Nothing),
            InferTy::Resolved(ty)
        );
        let at = reference(&ctx, name);
        assert_eq!(ctx.kotlin_callable_refs[&at].property_mutable, property);
        assert!(!ctx.kotlin_callable_refs[&at].adapted);
        assert_eq!(
            ctx.kotlin_reference_sites.get(&at),
            Some(&(None, false, name.into()))
        );
    }
    let reflected = reflection(&ctx, "kotlin.reflect", "KFunction1", &[value, value]);
    let extension = function(&ctx, Some(value), &[], value, false);
    let InferTy::Resolved(actual) = infer_reference(&mut ctx, "extend", Expected::Nothing) else {
        panic!("standalone extension reference");
    };
    let TypeKind::Intersection(parts) = actual.kind(ctx.db) else {
        panic!("standalone extension must retain both callable views");
    };
    assert_eq!(parts.as_ref(), &[reflected, extension]);
    assert_eq!(
        ctx.kotlin_reference_sites.get(&reference(&ctx, "extend")),
        Some(&(Some(value), false, "extend".into()))
    );
    let generic = reference(&ctx, "generic");
    assert!(
        matches!(infer_reference(&mut ctx, "generic", Expected::Nothing), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert!(!ctx.kotlin_callable_refs.contains_key(&generic));
    assert!(!ctx.kotlin_reference_sites.contains_key(&generic));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_standalone_fallback_retains_single_declaration_and_declines_overloads() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class Value
class Other
fun single(x:Value): Value = x
fun overloaded(x:Value): Value = x
fun overloaded(x:Other): Other = x
fun use() { ::single; ::overloaded }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let value = nominal(&ctx, "Value");
    let other = nominal(&ctx, "Other");
    let target = function(&ctx, None, &[other], other, false);
    assert_eq!(fit(&ctx, "single", target), CallableRefFit::Inapplicable);
    let declared = function(&ctx, None, &[value], value, false);
    assert_eq!(
        typed_reference(&mut ctx, "single", target),
        InferTy::Resolved(declared)
    );
    let single = reference(&ctx, "single");
    assert!(
        ctx.in_progress
            .method_ref_resolutions
            .get(single)
            .is_some_and(Option::is_some)
    );
    assert!(!ctx.kotlin_callable_refs[&single].adapted);
    assert!(
        matches!(infer_reference(&mut ctx, "overloaded", Expected::Nothing), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    let overloaded = reference(&ctx, "overloaded");
    assert!(
        ctx.in_progress
            .method_ref_resolutions
            .get(overloaded)
            .is_none()
    );
    assert!(!ctx.kotlin_callable_refs.contains_key(&overloaded));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_constraint_evidence_lifts_only_unadapted_references_for_reflective_formals() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "package kotlin.reflect\ninterface KFunction0<R>\ninterface KMutableProperty0<R>",
    );
    let (file, _) = db.add_kotlin(
        "class Value\nclass Generic<T>\nfun plain(): Value = Value()\nvar variable: Value = Value()\nfun withDefault(x:Value=Value()): Value=x\nfun use() { ::plain; ::variable; ::withDefault; 0 }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let value = nominal(&ctx, "Value");
    let signature = function(&ctx, None, &[], value, false);
    let type_param = Type::new(
        ctx.db,
        TypeKind::TypeParam {
            owner: class(&ctx, "Generic"),
            index: 0,
        },
        Nullability::NotNull,
    );
    let error = Type::new_error(ctx.db);
    for (name, family, adapted) in [
        ("plain", "KFunction0", false),
        ("variable", "KMutableProperty0", false),
        ("withDefault", "KFunction0", true),
    ] {
        assert_eq!(
            typed_reference(&mut ctx, name, signature),
            InferTy::Resolved(signature)
        );
        let at = reference(&ctx, name);
        let reflected = reflection(&ctx, "kotlin.reflect", family, &[value]);
        let lifted = if adapted { signature } else { reflected };
        assert_eq!(ctx.kotlin_callable_refs[&at].adapted, adapted);
        for formal in [type_param, reflected] {
            assert_eq!(
                callable_ref_mod::reflected_type_for_target(&ctx, at, formal, signature),
                lifted
            );
            for fit in [
                CallableRefFit::Unknown,
                CallableRefFit::Inapplicable,
                CallableRefFit::Direct(signature),
            ] {
                assert_eq!(fit.constraint_type(&ctx, at, formal, signature), lifted);
            }
        }
        assert_eq!(
            callable_ref_mod::reflected_type_for_target(&ctx, at, signature, signature),
            signature
        );
        assert_eq!(
            callable_ref_mod::reflected_type_for_target(&ctx, at, type_param, value),
            value
        );
        assert_eq!(
            CallableRefFit::Direct(signature).constraint_type(&ctx, at, type_param, error),
            signature
        );
        assert_eq!(
            CallableRefFit::Adapted(signature).constraint_type(&ctx, at, type_param, error),
            signature
        );
    }
    let literal = expression(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert_eq!(
        callable_ref_mod::reflected_type_for_target(&ctx, literal, type_param, signature),
        signature
    );
}
