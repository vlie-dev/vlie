// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn kind_fits_target_enforces_reflection_families() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin.reflect\ninterface KCallable<out R>\ninterface KFunction<out R>: KCallable<R>, kotlin.Function<R>\ninterface KProperty<out R>: KCallable<R>\ninterface KMutableProperty<R>: KProperty<R>\ninterface KFunction0<out R>: KFunction<R>\ninterface KProperty0<out R>: KProperty<R>\ninterface KMutableProperty0<R>: KProperty0<R>, KMutableProperty<R>");
    db.add_kotlin("package kotlin\ninterface Function<out R>");
    let (file, _) = db.add_kotlin("class C\nfun make(): C = C()\nval immutable: C = C()\nvar mutable: C = C()\nfun use() { ::make; ::C; ::immutable; ::mutable }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 4);
    let c = nominal(&ctx, "C");
    let names = ["make", "C", "immutable", "mutable"];
    let target = function(&ctx, None, &[], c, false);
    for name in names {
        assert!(
            matches!(fit(&ctx, name, target), CallableRefFit::Direct(_)),
            "{name}"
        );
        let callback = Expected::CallbackInputs(Arc::new(CallbackInputs {
            receiver: None,
            params: Box::default(),
            suspend: false,
        }));
        assert_eq!(
            infer_reference(&mut ctx, name, callback),
            InferTy::Resolved(target),
            "{name}"
        );
    }
    let cases = [
        ("kotlin.reflect", "KFunction0", [true, true, false, false]),
        ("kotlin.reflect", "KProperty0", [false, false, true, true]),
        (
            "kotlin.reflect",
            "KMutableProperty0",
            [false, false, false, true],
        ),
        ("kotlin.reflect", "KCallable", [true; 4]),
        ("kotlin.reflect", "KFunction", [true, true, false, false]),
        ("kotlin", "Function", [true, true, false, false]),
        ("kotlin.reflect", "KProperty", [false, false, true, true]),
        (
            "kotlin.reflect",
            "KMutableProperty",
            [false, false, false, true],
        ),
    ];
    for (package, family, fits) in cases {
        let target = reflection(&ctx, package, family, &[c]);
        for (name, accepted) in names.into_iter().zip(fits) {
            let actual = fit(&ctx, name, target);
            if accepted {
                assert!(
                    matches!(actual, CallableRefFit::Direct(_)),
                    "{family} {name}: {actual:?}"
                );
            } else {
                assert_eq!(actual, CallableRefFit::Inapplicable, "{family} {name}");
            }
        }
    }
}

#[test]
fn signature_requires_every_type_to_be_resolved() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class Known
class Box<T>
fun badReturn(): Missing = badReturn()
fun badParameter(x:Missing): Known = Known()
fun <T:Missing> badBound(x:T): T = x
fun <T:Known> goodBound(x:T): T = x
fun good(x:Known): Known = x
fun goodEmpty(): Known = Known()
fun Box<Missing>.badExtension(): Known = Known()
fun Box<Known>.goodExtension(): Known = Known()
fun use(box:Box<Known>) {
    ::badReturn; ::badParameter; ::badBound; ::goodBound; ::good; ::goodEmpty
    box::badExtension; box::goodExtension
}
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 10);
    for name in ["badReturn", "badParameter", "badBound"] {
        assert!(
            !callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, reference(&ctx, name)),
            "{name}"
        );
    }
    for name in ["goodBound", "good", "goodEmpty"] {
        assert!(
            callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, reference(&ctx, name)),
            "{name}"
        );
    }
    let known = nominal(&ctx, "Known");
    let target = function(&ctx, None, &[known], known, false);
    assert_eq!(
        fit(&ctx, "goodBound", target),
        CallableRefFit::Direct(target)
    );
    assert_eq!(
        typed_reference(&mut ctx, "goodBound", target),
        InferTy::Resolved(target)
    );
    let facade = vlie_declaration_index::source_facade(ctx.db, file).expect("fixture facade");
    assert_eq!(
        ctx.in_progress
            .method_ref_resolutions
            .get(reference(&ctx, "goodBound")),
        Some(&Some((facade, 5)))
    );
    let box_ty = applied(&ctx, "Box", &[known]);
    for name in ["badExtension", "goodExtension"] {
        let at = reference(&ctx, name);
        let Expr::MethodRef {
            receiver: Some(receiver),
            ..
        } = ctx.bwsm.body.exprs[at]
        else {
            panic!("bound extension")
        };
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(box_ty));
    }
    // Both extensions are reachable; their written receiver types are the
    // only difference relevant to signature completeness.
    let target = function(&ctx, None, &[], known, false);
    for (name, index, judgeable) in [("badExtension", 8, false), ("goodExtension", 9, true)] {
        assert_eq!(
            callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, reference(&ctx, name)),
            judgeable,
            "{name}"
        );
        assert_eq!(
            typed_reference(&mut ctx, name, target),
            InferTy::Resolved(target)
        );
        assert_eq!(
            ctx.in_progress
                .method_ref_resolutions
                .get(reference(&ctx, name)),
            Some(&Some((facade, index)))
        );
    }
    let wrong = function(&ctx, None, &[known], known, false);
    assert_eq!(fit(&ctx, "badExtension", wrong), CallableRefFit::Unknown);
    assert_eq!(
        fit(&ctx, "goodExtension", wrong),
        CallableRefFit::Inapplicable
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn parameter_and_return_direction_follow_function_subtyping() {
    let (mut db, file) = TestDb::single_kotlin(
        "open class Base\nclass Sub: Base()\nclass Other\nfun wide(x:Base): Sub = Sub()\nfun narrow(x:Sub): Base = x\nfun use() { ::wide; ::narrow }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 5);
    let base = nominal(&ctx, "Base");
    let sub = nominal(&ctx, "Sub");
    let other = nominal(&ctx, "Other");
    let target = function(&ctx, None, &[sub], base, false);
    assert_eq!(
        fit(&ctx, "wide", target),
        CallableRefFit::Direct(function(&ctx, None, &[base], sub, false))
    );
    for (name, params, ret) in [
        ("narrow", vec![base], sub),
        ("wide", vec![other], base),
        ("wide", vec![sub], other),
        ("wide", vec![], base),
        ("wide", vec![sub, sub], base),
    ] {
        assert_eq!(
            fit(&ctx, name, function(&ctx, None, &params, ret, false)),
            CallableRefFit::Inapplicable
        );
    }
}

#[test]
fn unbound_receiver_requires_first_argument_and_bound_receiver_must_fit() {
    let (mut db, file) = TestDb::single_kotlin(
        "open class Base\nclass Sub: Base()\nclass Other\nfun Base.ext(): Sub = Sub()\nfun use(s:Sub) { Sub::ext; s::ext }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 4);
    let base = nominal(&ctx, "Base");
    let sub = nominal(&ctx, "Sub");
    let other = nominal(&ctx, "Other");
    let refs: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::MethodRef { receiver, .. } => Some((id, *receiver)),
            _ => None,
        })
        .collect();
    assert_eq!(refs.len(), 2);
    // Source order distinguishes the unbound classifier and bound expression.
    let unbound = refs[0].0;
    let bound = refs[1].0;
    let receiver = refs[1].1.expect("bound expression");
    if let Some(receiver) = refs[0].1 {
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(sub));
        let owner = class(&ctx, "Sub");
        ctx.in_progress.record_type_name(receiver, owner);
    }
    for (params, accepted) in [(vec![sub], true), (vec![base], false), (vec![], false)] {
        let target = function(&ctx, None, &params, sub, false);
        let actual = callable_ref_mod::check_against_target::<InferenceWalk>(&ctx, unbound, target);
        assert_eq!(
            matches!(actual, CallableRefFit::Direct(_)),
            accepted,
            "{params:?}: {actual:?}"
        );
    }
    let target = function(&ctx, None, &[], sub, false);
    ctx.in_progress
        .record_expr(receiver, InferTy::Resolved(other));
    assert!(!matches!(
        callable_ref_mod::check_against_target::<InferenceWalk>(&ctx, bound, target),
        CallableRefFit::Direct(_)
    ));
    ctx.in_progress
        .record_expr(receiver, InferTy::Resolved(sub));
    assert!(matches!(
        callable_ref_mod::check_against_target::<InferenceWalk>(&ctx, bound, target),
        CallableRefFit::Direct(_)
    ));
}

#[test]
fn nullable_bound_receiver_requires_nullable_extension() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Target\nfun Target.regular(): Target = this\nfun Target?.nullable(): Target? = this\nfun use(t:Target?) { t::regular; t::nullable }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let nullable = nominal(&ctx, "Target").with_top_nullability(ctx.db, Nullability::Nullable);
    for name in ["regular", "nullable"] {
        let at = reference(&ctx, name);
        let Expr::MethodRef {
            receiver: Some(receiver),
            ..
        } = ctx.bwsm.body.exprs[at]
        else {
            panic!("bound receiver")
        };
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(nullable));
    }
    let target = function(&ctx, None, &[], nullable, false);
    assert!(!matches!(
        fit(&ctx, "regular", target),
        CallableRefFit::Direct(_)
    ));
    assert!(matches!(
        fit(&ctx, "nullable", target),
        CallableRefFit::Direct(_)
    ));
}

#[test]
fn omitted_defaults_are_adaptations_and_reflection_rejects_them() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin.reflect\ninterface KFunction1<P,R>");
    let (file, _) = db.add_kotlin("class C\nfun pick(a:C,b:C=a): C = b\nfun use() { ::pick }");
    db.seal_workspace();
    let ctx = context(&db, file, 2);
    let c = nominal(&ctx, "C");
    let one = function(&ctx, None, &[c], c, false);
    let two = function(&ctx, None, &[c, c], c, false);
    assert_eq!(fit(&ctx, "pick", one), CallableRefFit::Adapted(one));
    assert_eq!(fit(&ctx, "pick", two), CallableRefFit::Direct(two));
    assert_eq!(
        fit(&ctx, "pick", function(&ctx, None, &[], c, false)),
        CallableRefFit::Inapplicable
    );
    assert_eq!(
        fit(
            &ctx,
            "pick",
            reflection(&ctx, "kotlin.reflect", "KFunction1", &[c, c])
        ),
        CallableRefFit::Inapplicable
    );
}

#[test]
fn vararg_matches_declared_array_or_expands_elements() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass IntArray");
    let (file, _) = db.add_kotlin("fun pick(vararg a:Int): Int = 0\nfun use() { ::pick }");
    db.seal_workspace();
    let ctx = context(&db, file, 1);
    let int = ctx.value_type(PrimitiveType::Int);
    let array = vlie_type_views::kotlin_view::vararg_parameter(ctx.db, ctx.view, int);
    assert!(!array.has_error(ctx.db));
    let target = function(&ctx, None, &[array], int, false);
    assert_eq!(fit(&ctx, "pick", target), CallableRefFit::Direct(target));
    for count in 0..=3 {
        let target = function(&ctx, None, &vec![int; count], int, false);
        assert_eq!(
            fit(&ctx, "pick", target),
            CallableRefFit::Adapted(target),
            "{count}"
        );
    }
    let wrong = ctx.value_type(PrimitiveType::Boolean);
    assert_eq!(
        fit(&ctx, "pick", function(&ctx, None, &[wrong], int, false)),
        CallableRefFit::Inapplicable
    );
}

#[test]
fn unit_and_suspend_adaptations_are_available_to_function_targets() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin.reflect\ninterface KSuspendFunction0<R>");
    let (file, _) = db.add_kotlin("fun regular(): Int = 1\nsuspend fun suspending(): Int = 1\nfun use() { ::regular; ::suspending }");
    db.seal_workspace();
    let ctx = context(&db, file, 2);
    let int = ctx.value_type(PrimitiveType::Int);
    let unit = ctx.unit_type();
    let target = function(&ctx, None, &[], unit, true);
    assert_eq!(
        fit(&ctx, "regular", target),
        CallableRefFit::Adapted(target)
    );
    assert_eq!(
        fit(
            &ctx,
            "regular",
            reflection(&ctx, "kotlin.reflect", "KSuspendFunction0", &[unit])
        ),
        CallableRefFit::Inapplicable
    );
    assert_eq!(
        fit(&ctx, "suspending", function(&ctx, None, &[], int, false)),
        CallableRefFit::Inapplicable
    );
}

#[test]
fn base_reflection_does_not_infer_own_generic_parameters() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin.reflect\ninterface KCallable<R>");
    let (file, _) = db.add_kotlin("fun regular(): Int = 1\nfun <T> generic(): T = generic()\nfun use() { ::regular; ::generic }");
    db.seal_workspace();
    let ctx = context(&db, file, 2);
    let int = ctx.value_type(PrimitiveType::Int);
    let target = reflection(&ctx, "kotlin.reflect", "KCallable", &[int]);
    assert!(matches!(
        fit(&ctx, "regular", target),
        CallableRefFit::Direct(_)
    ));
    assert_eq!(fit(&ctx, "generic", target), CallableRefFit::Unknown);
}

#[test]
fn generic_producer_ref_targeting_unit_solves_without_coercion() {
    let (mut db, file) = TestDb::single_kotlin(
        "fun <T> make(): T = make()\nfun <T> id(x:T): T = x\nfun use() { ::make; ::id }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let make = expression(
        &ctx,
        |e| matches!(e, Expr::MethodRef { method_name, .. } if method_name == "make"),
    );
    let id = expression(
        &ctx,
        |e| matches!(e, Expr::MethodRef { method_name, .. } if method_name == "id"),
    );
    let unit = ctx.unit_type();
    let int = ctx.value_type(PrimitiveType::Int);
    for (at, name, target, adapted) in [
        (make, "make", function(&ctx, None, &[], unit, false), false),
        (id, "id", function(&ctx, None, &[int], unit, false), true),
    ] {
        ctx.push_expected(Expected::Type(InferTy::Resolved(target)));
        let ty = callable_ref_mod::infer_kotlin_callable_ref::<InferenceWalk>(
            &mut ctx, at, None, None, name,
        );
        ctx.pop_expected();
        assert_eq!(ty, InferTy::Resolved(target), "{name}");
        assert_eq!(
            ctx.kotlin_callable_refs.get(&at).map(|meta| meta.adapted),
            Some(adapted),
            "{name}"
        );
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn coverage_mutable_property_reflection_requires_invariant_value_type() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin.reflect\ninterface KProperty0<out R>\ninterface KMutableProperty0<R>: KProperty0<R>\ninterface KProperty1<in T,out R>\ninterface KMutableProperty1<in T,R>: KProperty1<T,R>");
    let (file, _) = db.add_kotlin(
        "open class Base\nclass Sub: Base()\nclass Holder { var member: Sub=Sub() }\nvar variable: Sub=Sub()\nfun use() { ::variable; Holder::member }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 4);
    let base = nominal(&ctx, "Base");
    let sub = nominal(&ctx, "Sub");
    let holder = nominal(&ctx, "Holder");
    let owner = class(&ctx, "Holder");
    seed_reference_receiver(&mut ctx, "member", holder, Some(owner));
    for (name, family, mutable_family, params) in [
        ("variable", "KProperty0", "KMutableProperty0", vec![]),
        ("member", "KProperty1", "KMutableProperty1", vec![holder]),
    ] {
        let mut args = params;
        args.push(base);
        let read_only = reflection(&ctx, "kotlin.reflect", family, &args);
        let mutable_wrong = reflection(&ctx, "kotlin.reflect", mutable_family, &args);
        *args.last_mut().expect("property result") = sub;
        let mutable_exact = reflection(&ctx, "kotlin.reflect", mutable_family, &args);
        assert_eq!(
            fit(&ctx, name, read_only),
            CallableRefFit::Direct(mutable_exact)
        );
        assert_eq!(fit(&ctx, name, mutable_wrong), CallableRefFit::Inapplicable);
        assert_eq!(
            fit(&ctx, name, mutable_exact),
            CallableRefFit::Direct(mutable_exact)
        );
        assert_eq!(
            typed_reference(&mut ctx, name, mutable_exact),
            InferTy::Resolved(mutable_exact)
        );
        assert_eq!(
            ctx.kotlin_callable_refs[&reference(&ctx, name)].property_mutable,
            Some(true)
        );
    }
}

#[test]
fn coverage_nontrailing_vararg_alignment_respects_required_and_defaulted_parameters() {
    let mut db = TestDb::new();
    db.add_kotlin("package kotlin\nclass IntArray");
    let (file, _) = db.add_kotlin(
        r#"
fun required(vararg x:Int, tail:Boolean): Int = 0
fun optional(vararg x:Int, tail:Boolean=true): Int = 0
fun prefix(head:Boolean=true, vararg x:Int, tail:Boolean=true): Int = 0
fun use() { ::required; ::optional; ::prefix }
"#,
    );
    db.seal_workspace();
    let ctx = context(&db, file, 3);
    let int = ctx.value_type(PrimitiveType::Int);
    let boolean = ctx.value_type(PrimitiveType::Boolean);
    let array = vlie_type_views::kotlin_view::vararg_parameter(ctx.db, ctx.view, int);
    assert!(!array.has_error(ctx.db));
    for (name, params, accepted, adapted) in [
        ("required", vec![array, boolean], true, false),
        ("required", vec![array], false, false),
        ("required", vec![int, boolean], false, false),
        ("required", vec![], false, false),
        ("optional", vec![array, boolean], true, false),
        ("optional", vec![array], true, true),
        ("optional", vec![], true, true),
        ("optional", vec![int, int], true, true),
        ("optional", vec![boolean], false, false),
        ("prefix", vec![], true, true),
        ("prefix", vec![boolean], true, true),
        ("prefix", vec![boolean, int, int], true, true),
        ("prefix", vec![boolean, array, boolean], true, false),
        ("prefix", vec![int], false, false),
    ] {
        let target = function(&ctx, None, &params, int, false);
        assert_eq!(
            fit(&ctx, name, target),
            if !accepted {
                CallableRefFit::Inapplicable
            } else if adapted {
                CallableRefFit::Adapted(target)
            } else {
                CallableRefFit::Direct(target)
            },
            "{name} {params:?}"
        );
    }
    assert_eq!(
        callable_ref_mod::formal_for_arg(&ctx, &[boolean, array], true, 1),
        Some(int)
    );
    assert_eq!(
        callable_ref_mod::formal_for_arg(&ctx, &[boolean, array], true, 50),
        Some(int)
    );
}
