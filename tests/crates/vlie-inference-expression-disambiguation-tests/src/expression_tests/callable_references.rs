// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, ExprId, MemberId};
use vlie_inference_context::{
    InferenceContext,
    context::{CallbackInputs, Expected},
    state::{ChangedSignatures, NewOverload},
};
use vlie_inference_expression_disambiguation::callable_ref_mod::{self, CallableRefFit};
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::{InferenceWalk, TestDb};
use vlie_type_model::{InferTy, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

use super::{class, context, expression, function, nominal};

fn reference<'db>(ctx: &InferenceContext<'db>, name: &str) -> ExprId<'db> {
    expression(
        ctx,
        |e| matches!(e, Expr::MethodRef { method_name, .. } if method_name == name),
    )
}

fn fit<'db>(ctx: &InferenceContext<'db>, name: &str, target: Type<'db>) -> CallableRefFit<'db> {
    callable_ref_mod::check_against_target::<InferenceWalk>(ctx, reference(ctx, name), target)
}

fn infer_reference<'db>(
    ctx: &mut InferenceContext<'db>,
    name: &str,
    expected: Expected<'db>,
) -> InferTy<'db> {
    let at = reference(ctx, name);
    let hir = ctx.bwsm.clone();
    let Expr::MethodRef {
        receiver,
        type_ref,
        method_name,
        ..
    } = &hir.body.exprs[at]
    else {
        unreachable!("callable reference")
    };
    ctx.push_expected(expected);
    let result = callable_ref_mod::infer_kotlin_callable_ref::<InferenceWalk>(
        ctx,
        at,
        *receiver,
        type_ref.as_ref(),
        method_name,
    );
    ctx.pop_expected();
    result
}

fn typed_reference<'db>(
    ctx: &mut InferenceContext<'db>,
    name: &str,
    target: Type<'db>,
) -> InferTy<'db> {
    infer_reference(ctx, name, Expected::Type(InferTy::Resolved(target)))
}

fn reflection<'db>(
    ctx: &InferenceContext<'db>,
    package: &str,
    name: &str,
    args: &[Type<'db>],
) -> Type<'db> {
    let base = vlie_declaration_index::resolve_type_id(ctx.db, package, name)
        .expect("reflection class in fixture");
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            outer: None,
            args: args.iter().copied().map(TypeArg::Invariant).collect(),
        },
        Nullability::NotNull,
    )
}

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

fn applied<'db>(ctx: &InferenceContext<'db>, name: &str, args: &[Type<'db>]) -> Type<'db> {
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: class(ctx, name),
            outer: None,
            args: args.iter().copied().map(TypeArg::Invariant).collect(),
        },
        Nullability::NotNull,
    )
}

fn seed_reference_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    name: &str,
    ty: Type<'db>,
    classifier: Option<TypeId<'db>>,
) {
    let at = reference(ctx, name);
    if let Expr::MethodRef {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[at]
    {
        ctx.in_progress.record_expr(receiver, InferTy::Resolved(ty));
        if let Some(owner) = classifier {
            ctx.in_progress.record_type_name(receiver, owner);
        }
    } else {
        assert!(
            classifier.is_some(),
            "bound reference must have an expression receiver"
        );
    }
}

#[test]
fn unbound_receiver_signature_preserves_incomplete_inherited_projection() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class Known
open class Box<T> { fun item(): Known = Known() }
class Good : Box<Known>()
class Bad : Box<Missing>()
fun use() { Box::item }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 4);
    let known = nominal(&ctx, "Known");
    let raw = nominal(&ctx, "Box");
    let owner = class(&ctx, "Box");
    seed_reference_receiver(&mut ctx, "item", raw, Some(owner));
    let good = nominal(&ctx, "Good");
    let good_target = function(&ctx, None, &[good], known, false);
    let instantiated = applied(&ctx, "Box", &[known]);
    assert_eq!(
        fit(&ctx, "item", good_target),
        CallableRefFit::Direct(function(&ctx, None, &[instantiated], known, false))
    );
    let bad = nominal(&ctx, "Bad");
    let bad_target = function(&ctx, None, &[bad], known, false);
    assert_eq!(fit(&ctx, "item", bad_target), CallableRefFit::Unknown);
    // Attribution can still recover the real member. The unbound parameter is
    // the projected Box<Missing>, carrying an error independently of the
    // declaration's known return and empty value parameter list.
    let InferTy::Resolved(actual) = typed_reference(&mut ctx, "item", bad_target) else {
        panic!("recovered reference")
    };
    let TypeKind::Function { params, ret, .. } = actual.kind(ctx.db) else {
        panic!("recovered callable signature")
    };
    assert_eq!(*ret, known);
    let [receiver] = params.as_ref() else {
        panic!("unbound receiver only")
    };
    let TypeKind::Applied { base, args, .. } = receiver.kind(ctx.db) else {
        panic!("projected receiver type")
    };
    assert_eq!(*base, owner);
    let [TypeArg::Invariant(arg)] = args.as_ref() else {
        panic!("projected receiver argument")
    };
    assert!(arg.has_error(ctx.db));
    assert!(receiver.has_error(ctx.db));
    let (selected_owner, index) = ctx
        .in_progress
        .method_ref_resolutions
        .get(reference(&ctx, "item"))
        .and_then(|resolved| *resolved)
        .expect("recovered member");
    assert_eq!(selected_owner, owner);
    assert_eq!(
        ctx.type_decl(owner)
            .member(ctx.db, index)
            .expect("selected member")
            .name
            .as_str(),
        "item"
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
fn selection_prefers_unadapted_then_fewer_defaults() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class C
fun pick(a:C,b:C=a): C = a
fun pick(a:C): C = a
fun defaults(a:C,b:C=a,c:C=a): C = a
fun defaults(a:C,b:C=a): C = a
fun use() { ::pick; ::defaults }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let c = nominal(&ctx, "C");
    let target = function(&ctx, None, &[c], c, false);
    let facade = vlie_declaration_index::source_facade(ctx.db, file).expect("fixture facade");
    for (name, index, adapted, expected_fit) in [
        ("pick", 2, false, CallableRefFit::Direct(target)),
        ("defaults", 4, true, CallableRefFit::Adapted(target)),
    ] {
        assert_eq!(fit(&ctx, name, target), expected_fit);
        assert_eq!(
            typed_reference(&mut ctx, name, target),
            InferTy::Resolved(target)
        );
        let at = reference(&ctx, name);
        assert_eq!(
            ctx.in_progress.method_ref_resolutions.get(at),
            Some(&Some((facade, index))),
            "{name}"
        );
        assert_eq!(
            ctx.kotlin_callable_refs
                .get(&at)
                .expect("reference facts")
                .adapted,
            adapted
        );
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn selection_prioritizes_direct_extension_then_member_before_default_count() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
class C
class R {
    fun direct(a:C,b:C=a): C = a
    fun tied(a:C): C = a
    fun adapted(a:C,b:C=a,c:C=a): C = a
}
fun R.direct(a:C): C = a
fun R.tied(a:C): C = a
fun R.adapted(a:C,b:C=a): C = a
fun use(r:R) { r::direct; r::tied; r::adapted }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let c = nominal(&ctx, "C");
    let r = nominal(&ctx, "R");
    let owner = class(&ctx, "R");
    let facade = vlie_declaration_index::source_facade(ctx.db, file).expect("fixture facade");
    let target = function(&ctx, None, &[c], c, false);
    for (name, expected_owner, adapted, value_params) in [
        ("direct", facade, false, 1),
        ("tied", owner, false, 1),
        ("adapted", owner, true, 3),
    ] {
        seed_reference_receiver(&mut ctx, name, r, None);
        let reached = vlie_inference_expression_disambiguation::qualified_call_candidates::extensions_in_scope(&ctx, reference(&ctx, name), name, r);
        assert_eq!(reached.len(), 1, "competing extension {name}");
        assert_eq!(
            fit(&ctx, name, target),
            if adapted {
                CallableRefFit::Adapted(target)
            } else {
                CallableRefFit::Direct(target)
            }
        );
        assert_eq!(
            typed_reference(&mut ctx, name, target),
            InferTy::Resolved(target)
        );
        let at = reference(&ctx, name);
        let (selected_owner, index) = ctx
            .in_progress
            .method_ref_resolutions
            .get(at)
            .and_then(|resolved| *resolved)
            .expect("selected declaration");
        assert_eq!(selected_owner, expected_owner, "{name}");
        let decl = ctx.type_decl(selected_owner);
        let member = decl.member(ctx.db, index).expect("selected member");
        assert_eq!(member.name.as_str(), name);
        if expected_owner == owner {
            let vlie_declaration_types::MemberDeclKind::Method { params, .. } = member.kind else {
                panic!("selected method")
            };
            assert_eq!(params.len(), value_params, "{name}");
        } else {
            assert_eq!(index, 2, "direct extension's source item");
        }
        assert_eq!(
            ctx.kotlin_callable_refs
                .get(&at)
                .expect("reference facts")
                .adapted,
            adapted,
            "{name}"
        );
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn selection_prefers_the_more_specific_parameter() {
    let (mut db, file) = TestDb::single_kotlin(
        "open class Base\nclass Sub: Base()\nfun pick(x:Base): Base = x\nfun pick(x:Sub): Sub = x\nfun use() { ::pick }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 4);
    let base = nominal(&ctx, "Base");
    let sub = nominal(&ctx, "Sub");
    let at = function(&ctx, None, &[sub], base, false);
    assert_eq!(
        fit(&ctx, "pick", at),
        CallableRefFit::Direct(function(&ctx, None, &[sub], sub, false))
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
fn constructor_collection_rejects_annotation_abstract_and_sealed_classes() {
    let (mut db, file) = TestDb::single_kotlin(
        "annotation class Ann\nabstract class Abstract\nsealed class Sealed\nclass Plain\ninterface Shape\nfun use() { ::Ann; ::Abstract; ::Sealed; ::Shape; ::Plain }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    for (name, kind) in [
        ("Ann", DiagnosticKind::KCallableReferenceLhsNotAClass),
        ("Abstract", DiagnosticKind::KAbstractClassInstantiated),
        ("Sealed", DiagnosticKind::KInvisibleReference),
        ("Shape", DiagnosticKind::KUnresolvedReference),
    ] {
        let target = function(&ctx, None, &[], nominal(&ctx, name), false);
        assert!(
            matches!(typed_reference(&mut ctx, name, target), InferTy::Resolved(t) if t.has_error(ctx.db)),
            "{name}"
        );
        assert_eq!(
            ctx.in_progress
                .diagnostics
                .last()
                .expect("constructor diagnostic")
                .kind,
            kind,
            "{name}"
        );
    }
    let plain = nominal(&ctx, "Plain");
    let target = function(&ctx, None, &[], plain, false);
    assert_eq!(fit(&ctx, "Plain", target), CallableRefFit::Direct(target));
    assert_eq!(
        typed_reference(&mut ctx, "Plain", target),
        InferTy::Resolved(target)
    );
    let at = reference(&ctx, "Plain");
    assert_eq!(
        ctx.kotlin_callable_refs
            .get(&at)
            .and_then(|meta| meta.property_mutable),
        None
    );
}

#[test]
fn local_value_does_not_become_a_declared_function_reference() {
    let (mut db, file) = TestDb::single_kotlin("fun use() { val local = 1; ::local }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 0);
    let local = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find(|(_, b)| b.name == "local")
        .expect("local")
        .0;
    let int = ctx.value_type(PrimitiveType::Int);
    ctx.binding_types.insert(local, InferTy::Resolved(int));
    let at = reference(&ctx, "local");
    assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at));
    let target = function(&ctx, None, &[], int, false);
    assert_eq!(fit(&ctx, "local", target), CallableRefFit::Unknown);
    assert!(
        matches!(typed_reference(&mut ctx, "local", target), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert!(ctx.in_progress.method_ref_resolutions.get(at).is_none());
}

#[test]
fn unqualified_callable_candidates_keep_declared_overloads() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nfun pick(a:A): A = a\nfun pick(b:B): B = b\nfun use() { ::pick; ::missing }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 4);
    let at = reference(&ctx, "pick");
    assert!(callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at));
    for name in ["A", "B"] {
        let ty = nominal(&ctx, name);
        let target = function(&ctx, None, &[ty], ty, false);
        assert_eq!(fit(&ctx, "pick", target), CallableRefFit::Direct(target));
    }
    assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(
        &ctx,
        reference(&ctx, "missing")
    ));
}

#[test]
fn reference_fit_proves_mismatch_only_with_complete_candidates() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nfun pick(a:A): A = a\nfun use() { ::pick; ::unknown; 1 }",
    );
    db.seal_workspace();
    let ctx = context(&db, file, 3);
    let a = nominal(&ctx, "A");
    let b = nominal(&ctx, "B");
    let pick = expression(
        &ctx,
        |e| matches!(e, Expr::MethodRef { method_name, .. } if method_name == "pick"),
    );
    let unknown = expression(
        &ctx,
        |e| matches!(e, Expr::MethodRef { method_name, .. } if method_name == "unknown"),
    );
    let target = function(&ctx, None, &[a], a, false);
    assert_eq!(
        callable_ref_mod::check_against_target::<InferenceWalk>(&ctx, pick, target),
        CallableRefFit::Direct(target)
    );
    assert_eq!(
        callable_ref_mod::check_against_target::<InferenceWalk>(
            &ctx,
            pick,
            function(&ctx, None, &[b], a, false)
        ),
        CallableRefFit::Inapplicable
    );
    assert_eq!(
        callable_ref_mod::check_against_target::<InferenceWalk>(&ctx, unknown, target),
        CallableRefFit::Unknown
    );
    assert_eq!(
        callable_ref_mod::check_against_target::<InferenceWalk>(
            &ctx,
            pick,
            Type::new_error(ctx.db)
        ),
        CallableRefFit::Unknown
    );
    let literal = expression(&ctx, |e| matches!(e, Expr::Literal(_)));
    assert_eq!(
        callable_ref_mod::check_against_target::<InferenceWalk>(&ctx, literal, target),
        CallableRefFit::Unknown
    );
}

#[test]
fn reference_changes_replace_followed_member_with_new_signature() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nclass C { fun select(a:A): A = a }\nfun use(c:C) { c::select }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let at = expression(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let receiver = match &ctx.bwsm.body.exprs[at] {
        Expr::MethodRef {
            receiver: Some(receiver),
            ..
        } => *receiver,
        _ => panic!("bound reference expected"),
    };
    let c = nominal(&ctx, "C");
    ctx.in_progress.record_expr(receiver, InferTy::Resolved(c));
    let a = nominal(&ctx, "A");
    let old_target = function(&ctx, None, &[a], a, false);
    assert_eq!(
        typed_reference(&mut ctx, "select", old_target),
        InferTy::Resolved(old_target)
    );
    let old = ctx
        .in_progress
        .method_ref_resolutions
        .get(at)
        .and_then(|resolved| *resolved)
        .expect("member identity");
    let member = MemberId::new(old.0, old.1);
    let b = nominal(&ctx, "B");
    let mut changes = ChangedSignatures::default();
    changes.followed.insert(member);
    changes.overloads.push(NewOverload {
        member,
        name: Some("select".into()),
        renamed_from: None,
        parameters: vec![b],
        variadic: false,
        inherited: true,
        access_changes: false,
    });
    ctx.changed_signatures = Some(Arc::new(changes));
    let new_target = function(&ctx, None, &[b], a, false);
    assert_eq!(
        fit(&ctx, "select", old_target),
        CallableRefFit::Inapplicable
    );
    assert_eq!(
        fit(&ctx, "select", new_target),
        CallableRefFit::Direct(new_target)
    );
    assert_eq!(
        typed_reference(&mut ctx, "select", new_target),
        InferTy::Resolved(new_target)
    );
    assert_eq!(
        ctx.in_progress.method_ref_resolutions.get(at),
        Some(&Some(old))
    );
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
fn callable_reference_finalize_retypes_arguments_with_selected_formal() {
    let (mut db, file) =
        TestDb::single_kotlin("class A\nfun read(a:A):A=a\nfun use(){ consume(::read, 1) }");
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let at = expression(&ctx, |e| matches!(e, Expr::MethodRef { .. }));
    let literal = expression(&ctx, |e| matches!(e, Expr::Literal(_)));
    let a = nominal(&ctx, "A");
    let formal = function(&ctx, None, &[a], a, false);
    ctx.in_progress.record_expr(literal, InferTy::IntLiteral);
    callable_ref_mod::finalize_callable_ref_args::<InferenceWalk>(
        &mut ctx,
        &[formal],
        false,
        &[at, literal],
    );
    assert_eq!(ctx.expr_ty(at), InferTy::Resolved(formal));
    assert!(
        ctx.in_progress
            .method_ref_resolutions
            .get(at)
            .is_some_and(Option::is_some)
    );
    assert_eq!(ctx.expr_ty(literal), InferTy::IntLiteral);
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn callable_reference_reports_constructor_failures() {
    let (mut db, file) = TestDb::single_kotlin(
        "annotation class Ann\nabstract class Abstract\nsealed class Sealed { fun inside() { ::Sealed } }\nfun use() { ::Ann; ::Abstract }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    for (name, kind) in [
        ("Ann", DiagnosticKind::KCallableReferenceLhsNotAClass),
        ("Abstract", DiagnosticKind::KAbstractClassInstantiated),
    ] {
        let target = function(&ctx, None, &[], nominal(&ctx, name), false);
        assert!(
            matches!(typed_reference(&mut ctx, name, target), InferTy::Resolved(t) if t.has_error(ctx.db))
        );
        let diagnostic = ctx
            .in_progress
            .diagnostics
            .last()
            .expect("constructor diagnostic");
        assert_eq!(diagnostic.kind, kind);
    }
    let inner = vlie_hir_queries::file_functions(ctx.db, file).into_iter().find(|func| {
        vlie_hir_queries::function_body(ctx.db, *func).body.exprs.iter().any(|(_, expr)| matches!(expr, Expr::MethodRef { method_name, .. } if method_name == "Sealed"))
    }).expect("reference in sealed class");
    let mut inner_ctx = vlie_test_mocks::inference::context_for_function(ctx.db, file, inner);
    let target = function(&inner_ctx, None, &[], nominal(&inner_ctx, "Sealed"), false);
    assert!(
        matches!(typed_reference(&mut inner_ctx, "Sealed", target), InferTy::Resolved(t) if t.has_error(inner_ctx.db))
    );
    assert_eq!(
        inner_ctx
            .in_progress
            .diagnostics
            .last()
            .expect("sealed constructor diagnostic")
            .kind,
        DiagnosticKind::KSealedClassInstantiated
    );
}

#[test]
fn callable_reference_reports_overload_ambiguity_and_inapplicability() {
    let (mut db, file) = TestDb::single_kotlin(
        "class A\nclass B\nclass C\nfun pick(a:A): A = a\nfun pick(b:B): B = b\nfun use() { ::pick; ::unknown }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let c = nominal(&ctx, "C");
    let target = function(&ctx, None, &[c], c, false);
    assert!(
        matches!(typed_reference(&mut ctx, "pick", target), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert_eq!(
        ctx.in_progress
            .diagnostics
            .last()
            .expect("inapplicability")
            .kind,
        DiagnosticKind::KInapplicableCandidate
    );
    assert!(
        matches!(typed_reference(&mut ctx, "unknown", target), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert_eq!(
        ctx.in_progress
            .diagnostics
            .last()
            .expect("unresolved reference")
            .kind,
        DiagnosticKind::KUnresolvedReference
    );

    let (mut db, file) = TestDb::single_kotlin(
        "interface Left\ninterface Right\nclass Both: Left, Right\nfun pick(a:Left): Both = Both()\nfun pick(a:Right): Both = Both()\nfun use() { ::pick }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let both = nominal(&ctx, "Both");
    let target = function(&ctx, None, &[both], both, false);
    assert!(
        matches!(typed_reference(&mut ctx, "pick", target), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    let diagnostic = ctx.in_progress.diagnostics.last().expect("ambiguity");
    assert_eq!(
        diagnostic.kind,
        DiagnosticKind::KOverloadResolutionAmbiguity
    );
    assert_eq!(
        diagnostic.range,
        ctx.expr_diagnostic_range(reference(&ctx, "pick"))
    );
}

#[test]
fn unparameterized_property_reference_recovers_type_argument_but_rejects_nullable_receiver() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Item\nclass Size\ninterface BoxList<out E> { val size: Size }\nfun use() { BoxList::size }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let at = reference(&ctx, "size");
    let base = class(&ctx, "BoxList");
    let item = nominal(&ctx, "Item");
    let size = nominal(&ctx, "Size");
    if let Expr::MethodRef {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[at]
    {
        let raw = vlie_test_mocks::inference::nominal(ctx.db, base, Nullability::NotNull);
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(raw));
        ctx.in_progress.record_type_name(receiver, base);
    }
    let parameterized = Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            outer: None,
            args: Box::new([TypeArg::Invariant(item)]),
        },
        Nullability::NotNull,
    );
    let target = function(&ctx, None, &[parameterized], size, false);
    assert_eq!(fit(&ctx, "size", target), CallableRefFit::Direct(target));
    let nullable = parameterized.with_top_nullability(ctx.db, Nullability::Nullable);
    assert_eq!(
        fit(&ctx, "size", function(&ctx, None, &[nullable], size, false)),
        CallableRefFit::Inapplicable
    );
}

#[test]
fn annotation_class_reference_selects_same_named_function_and_rejects_nested_annotation() {
    let (mut db, file) = TestDb::single_kotlin(
        "annotation class Foo\nfun Foo(): Int = 1\nclass Outer { annotation class NestedAnn }\nfun use() { ::Foo; Outer::NestedAnn }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let int = ctx.value_type(PrimitiveType::Int);
    let target = function(&ctx, None, &[], int, false);
    assert_eq!(
        typed_reference(&mut ctx, "Foo", target),
        InferTy::Resolved(target)
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
    let nested = reference(&ctx, "NestedAnn");
    if let Expr::MethodRef {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[nested]
    {
        let owner = class(&ctx, "Outer");
        let outer = nominal(&ctx, "Outer");
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(outer));
        ctx.in_progress.record_type_name(receiver, owner);
    }
    assert!(
        matches!(infer_reference(&mut ctx, "NestedAnn", Expected::Nothing), InferTy::Resolved(t) if t.has_error(ctx.db))
    );
    assert_eq!(
        ctx.in_progress
            .diagnostics
            .last()
            .expect("annotation constructor diagnostic")
            .kind,
        DiagnosticKind::KCallableReferenceLhsNotAClass
    );
}

#[test]
fn overloaded_nullable_receiver_selects_nullable_extension_only() {
    let (mut db, file) = TestDb::single_kotlin(
        "class Target\nclass ResA\nclass ResB\nfun Target?.ext(): ResA = ResA()\nfun Target.ext(): ResB = ResB()\nfun use(s: Target?) { s::ext }",
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let at = reference(&ctx, "ext");
    let Expr::MethodRef {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[at]
    else {
        panic!("bound receiver")
    };
    let nullable = nominal(&ctx, "Target").with_top_nullability(ctx.db, Nullability::Nullable);
    ctx.in_progress
        .record_expr(receiver, InferTy::Resolved(nullable));
    let good = function(&ctx, None, &[], nominal(&ctx, "ResA"), false);
    let bad = function(&ctx, None, &[], nominal(&ctx, "ResB"), false);
    assert_eq!(fit(&ctx, "ext", good), CallableRefFit::Direct(good));
    assert!(!matches!(fit(&ctx, "ext", bad), CallableRefFit::Direct(_)));
    assert_eq!(
        typed_reference(&mut ctx, "ext", good),
        InferTy::Resolved(good)
    );
    assert!(
        ctx.kotlin_callable_refs
            .get(&at)
            .is_some_and(|meta| meta.accepts_nullable_receiver)
    );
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
fn bound_generic_member_reference_projects_receiver_and_method_bounds() {
    let (mut db, file) = TestDb::single_kotlin(
        r#"
open class Value
class DerivedValue : Value()
class Other
open class Container<T> {
    fun replace(value:T): T = value
    fun <U:T> constrained(value:U): U = value
}
class DerivedContainer : Container<Value>()
fun use(receiver:DerivedContainer) { receiver::replace; receiver::constrained }
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 5);
    let value = nominal(&ctx, "Value");
    let derived = nominal(&ctx, "DerivedValue");
    let other = nominal(&ctx, "Other");
    let receiver = nominal(&ctx, "DerivedContainer");
    let owner = class(&ctx, "Container");
    ctx.record_lowering_facts = true;
    for name in ["replace", "constrained"] {
        seed_reference_receiver(&mut ctx, name, receiver, None);
        let at = reference(&ctx, name);
        assert!(
            callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at),
            "{name}"
        );
        let wrong = function(&ctx, None, &[other], other, false);
        assert_eq!(
            fit(&ctx, name, wrong),
            CallableRefFit::Inapplicable,
            "{name}"
        );
        let target = function(&ctx, None, &[derived], value, false);
        let expected = if name == "replace" {
            function(&ctx, None, &[value], value, false)
        } else {
            function(&ctx, None, &[derived], derived, false)
        };
        assert_eq!(
            fit(&ctx, name, target),
            CallableRefFit::Direct(expected),
            "{name}"
        );
        assert_eq!(
            typed_reference(&mut ctx, name, target),
            InferTy::Resolved(expected),
            "{name}"
        );
        let (actual_owner, index) = ctx
            .in_progress
            .method_ref_resolutions
            .get(at)
            .and_then(|resolved| *resolved)
            .expect("projected inherited declaration");
        assert_eq!(actual_owner, owner);
        assert_eq!(
            ctx.type_decl(owner)
                .member(ctx.db, index)
                .expect("selected declaration")
                .name
                .as_str(),
            name
        );
        assert_eq!(
            ctx.kotlin_reference_sites.get(&at),
            Some(&(Some(receiver), true, name.into()))
        );
        assert!(
            !ctx.kotlin_callable_refs
                .get(&at)
                .expect("reference metadata")
                .adapted
        );
    }
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn local_reference_requires_attributed_non_generic_binding_and_keeps_generic_bound() {
    use vlie_name_resolution::ResolvedName;

    let (mut db, file) = TestDb::single_kotlin(
        r#"
open class Base
class Sub : Base()
class Other
fun use() {
    fun regular(a:Base): Sub = Sub()
    fun <T:Base> generic(a:T): T = a
    fun <T:Missing> broken(a:T): T = a
    ::regular; ::generic; ::broken
}
"#,
    );
    db.seal_workspace();
    let mut ctx = context(&db, file, 3);
    let base = nominal(&ctx, "Base");
    let sub = nominal(&ctx, "Sub");
    let other = nominal(&ctx, "Other");
    let target = function(&ctx, None, &[sub], base, false);
    let at = reference(&ctx, "regular");
    let names = callable_ref_mod::referenced_names(&ctx, at, "regular");
    let [ResolvedName::Local(binding)] = names.as_slice() else {
        panic!("local declaration: {names:?}")
    };
    let binding = *binding;
    assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at));
    assert_eq!(fit(&ctx, "regular", target), CallableRefFit::Unknown);
    let regular = function(&ctx, None, &[base], sub, false);
    ctx.binding_types
        .insert(binding, InferTy::Resolved(regular));
    assert!(callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at));
    assert_eq!(
        fit(&ctx, "regular", target),
        CallableRefFit::Direct(regular)
    );
    assert_eq!(
        typed_reference(&mut ctx, "regular", target),
        InferTy::Resolved(regular)
    );
    assert_eq!(ctx.in_progress.method_ref_resolutions.get(at), None);
    assert!(
        !ctx.kotlin_callable_refs
            .get(&at)
            .expect("local reference facts")
            .adapted
    );
    // Generic local references resolve their own type parameters from the
    // declaration without requiring the fallback attributed function type.
    let chosen = function(&ctx, None, &[sub], sub, false);
    assert!(callable_ref_mod::is_judgeable::<InferenceWalk>(
        &ctx,
        reference(&ctx, "generic")
    ));
    assert_eq!(fit(&ctx, "generic", target), CallableRefFit::Direct(chosen));
    assert_eq!(
        typed_reference(&mut ctx, "generic", target),
        InferTy::Resolved(chosen)
    );
    assert_eq!(
        fit(
            &ctx,
            "generic",
            function(&ctx, None, &[other], other, false)
        ),
        CallableRefFit::Inapplicable
    );
    assert!(!callable_ref_mod::is_judgeable::<InferenceWalk>(
        &ctx,
        reference(&ctx, "broken")
    ));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

#[test]
fn captured_function_reference_reads_lexical_binding_from_declaring_body() {
    use vlie_inference_context::context::LivePclaFrame;
    use vlie_name_resolution::ResolvedName;

    let (mut db, file) = TestDb::single_kotlin(
        r#"
class Input
class Result
class Wrong
fun use() {
    fun local(a:Input): Result = Result()
    class Nested { fun reference() { ::local } }
    Nested()
}
"#,
    );
    db.seal_workspace();
    let outer = context(&db, file, 3);
    let binding = outer
        .bwsm
        .body
        .bindings
        .iter()
        .find_map(|(id, b)| (b.name == "local").then_some(id))
        .expect("outer function binding");
    let nested = vlie_hir_queries::file_functions(outer.db, file).into_iter().find(|func| {
        vlie_hir_queries::function_body(outer.db, *func).body.exprs.iter().any(|(_, e)| matches!(e, Expr::MethodRef { method_name, .. } if method_name == "local"))
    }).expect("nested function body");
    let mut ctx = vlie_test_mocks::inference::context_for_function(outer.db, file, nested);
    let at = reference(&ctx, "local");
    assert_eq!(
        callable_ref_mod::referenced_names(&ctx, at, "local").as_slice(),
        &[ResolvedName::Captured {
            owner: outer.func,
            binding
        }]
    );
    let input = nominal(&ctx, "Input");
    let result = nominal(&ctx, "Result");
    let wrong = nominal(&ctx, "Wrong");
    let actual = function(&ctx, None, &[input], result, false);
    let inner_class = nested.inner_class(ctx.db).expect("local class");
    ctx.live_pcla_ancestors.insert(
        outer.func,
        Arc::new(LivePclaFrame {
            bindings: [(binding, actual)].into_iter().collect(),
            receivers: Default::default(),
            class: inner_class,
            facts: Default::default(),
            aliases: Default::default(),
            implicit_params: None,
        }),
    );
    assert!(callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at));
    assert_eq!(
        fit(&ctx, "local", function(&ctx, None, &[wrong], result, false)),
        CallableRefFit::Inapplicable
    );
    assert_eq!(fit(&ctx, "local", actual), CallableRefFit::Direct(actual));
    assert_eq!(
        typed_reference(&mut ctx, "local", actual),
        InferTy::Resolved(actual)
    );
    assert!(ctx.kotlin_callable_refs.contains_key(&at));
    assert!(ctx.in_progress.diagnostics.is_empty());
}

fn attach_binary_fixtures(db: &mut TestDb, names: &[&str]) {
    use std::path::Path;
    use vlie_salsa::{ClasspathInput, ContentHash, JarEntry};
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jars: Vec<_> = names
        .iter()
        .map(|name| {
            let path = root.join(name);
            let bytes = std::fs::read(&path).expect("committed fixture jar");
            let hash = ContentHash::of_bytes(&bytes);
            JarEntry::new(path, *hash.as_bytes())
        })
        .collect();
    let classpath = ClasspathInput::new(db.db(), jars.into());
    db.db_mut().set_classpath(classpath);
}

#[test]
fn binary_callable_reference_uses_metadata_projected_signature_and_member_identity() {
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(
        r#"
import lib.calls.Box
import lib.calls.launch
class Value
class Other
fun use(b:Box<Value>) { b::member; b::item; ::launch }
"#,
    );
    // The class-file hierarchy explicitly names java.lang.Object. Supply
    // that root locally to keep the fixture independent of an installed JDK.
    db.add_java("package java.lang; public class Object {}");
    attach_binary_fixtures(&mut db, &["kotlin-callables.jar", "stdlib-slice.jar"]);
    db.seal_workspace();
    let mut ctx = context(&db, file, 2);
    let value = nominal(&ctx, "Value");
    let other = nominal(&ctx, "Other");
    let owner =
        vlie_declaration_index::classpath_type_id_from(ctx.db, ctx.file, "lib.calls", "Box")
            .expect("binary Box");
    assert_eq!(owner.origin(ctx.db), DeclOrigin::Bytecode);
    let box_ty = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: owner,
            args: Box::new([TypeArg::Invariant(value)]),
            outer: None,
        },
        Nullability::NotNull,
    );
    let target = function(&ctx, None, &[], value, false);
    for (name, property) in [("member", None), ("item", Some(false))] {
        seed_reference_receiver(&mut ctx, name, box_ty, None);
        let at = reference(&ctx, name);
        assert!(
            callable_ref_mod::is_judgeable::<InferenceWalk>(&ctx, at),
            "{name}"
        );
        assert_eq!(
            fit(&ctx, name, target),
            CallableRefFit::Direct(target),
            "{name}"
        );
        assert_eq!(
            fit(&ctx, name, function(&ctx, None, &[], other, false)),
            CallableRefFit::Inapplicable,
            "{name}"
        );
        assert_eq!(
            typed_reference(&mut ctx, name, target),
            InferTy::Resolved(target)
        );
        let (selected_owner, index) = ctx
            .in_progress
            .method_ref_resolutions
            .get(at)
            .and_then(|resolved| *resolved)
            .expect("binary member resolution");
        assert_eq!(selected_owner, owner);
        assert_eq!(
            ctx.type_decl(owner)
                .member(ctx.db, index)
                .expect("binary declaration")
                .name
                .as_str(),
            name
        );
        assert_eq!(
            ctx.kotlin_callable_refs
                .get(&at)
                .expect("reference metadata")
                .property_mutable,
            property
        );
    }
    let int = ctx.value_type(PrimitiveType::Int);
    let target = function(&ctx, None, &[int], int, false);
    assert_eq!(fit(&ctx, "launch", target), CallableRefFit::Direct(target));
    assert_eq!(
        typed_reference(&mut ctx, "launch", target),
        InferTy::Resolved(target)
    );
    let facade = vlie_declaration_index::classpath_type_id_from(
        ctx.db,
        ctx.file,
        "lib.calls",
        "CallablesKt",
    )
    .expect("binary facade");
    let (owner, index) = ctx
        .in_progress
        .method_ref_resolutions
        .get(reference(&ctx, "launch"))
        .and_then(|resolved| *resolved)
        .expect("binary top-level function");
    assert_eq!(owner, facade);
    assert_eq!(
        ctx.type_decl(owner)
            .member(ctx.db, index)
            .expect("binary function declaration")
            .name
            .as_str(),
        "launch"
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}
