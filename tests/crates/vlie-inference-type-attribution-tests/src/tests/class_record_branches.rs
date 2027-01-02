// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use attribution::class_facts;
use std::cell::Cell;
use vlie_hir_queries::{
    ClassImplicitParams, ImplicitParam, InnerClass, NarrowTarget, Narrowing, ParameterlessLambda,
};
use vlie_inference_constraints::{Bound, BoundKind, BoundSource};
use vlie_inference_context::{ExprWalk, state::CallCandidates};
use vlie_name_resolution::{ConventionName, ResolvedName};
use vlie_type_model::InferVarFlavour;

thread_local! { static CHILDREN: Cell<usize> = const { Cell::new(0) }; }

#[derive(Clone, Copy)]
struct ControlledWalk;

#[test]
fn branch_hidden_implicit_it_facts_follow_retained_root_and_nested_property_aliases() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Box(val child:Box?)\nfun f() { outer { middle { val keep=it; val child=it.child; inner { class Local { fun f()=it }; Local() } } } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 1);
    ctx.stage = vlie_inference_context::InferenceStage::Types;
    let mut lambdas: Vec<_> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| matches!(e, Expr::Lambda { .. }).then_some(id))
        .collect();
    lambdas.sort_by_key(|&id| ctx.expr_position(id));
    assert_eq!(lambdas.len(), 3);
    let target = |index: usize| NarrowTarget::ImplicitIt(ParameterlessLambda::Own(lambdas[index]));
    let hidden = target(1);
    let lost = target(0);
    let visible = target(2);
    let binding = |name| {
        ctx.bwsm
            .body
            .bindings
            .iter()
            .find(|(_, b)| b.name.as_str() == name)
            .expect("binding")
            .0
    };
    let keep = NarrowTarget::Local(binding("keep"));
    let child = NarrowTarget::Local(binding("child"));
    let property = |base| NarrowTarget::qualified(base, ["child".into()]);
    let deeper = |base| NarrowTarget::qualified(base, ["child".into(), "value".into()]);
    ctx.refinements.alias(&keep, &hidden);
    ctx.refinements.alias(&child, &property(hidden.clone()));
    for narrowed in [
        hidden.clone(),
        deeper(hidden.clone()),
        lost.clone(),
        visible.clone(),
        property(visible.clone()),
    ] {
        ctx.refinements.narrow_target(&narrowed, Narrowing::NotNull);
    }
    let class = InnerClass::Local(0);
    assert_eq!(
        ControlledWalk::record_implicit_it_at_class(&mut ctx, class),
        Some(ParameterlessLambda::Own(lambdas[2]))
    );
    class_facts::record::<ControlledWalk>(&mut ctx, class);
    let facts = &ctx.class_facts[&class];
    let aliases = &ctx.class_aliases[&class];
    let enclosing = NarrowTarget::ImplicitIt(ParameterlessLambda::Enclosing);
    assert!(facts.contains(&(keep.clone(), Narrowing::NotNull)));
    assert!(facts.contains(&(deeper(keep.clone()), Narrowing::NotNull)));
    assert!(facts.contains(&(enclosing.clone(), Narrowing::NotNull)));
    assert!(facts.contains(&(property(enclosing), Narrowing::NotNull)));
    assert!(!facts.iter().any(|(place, _)| place.is_within(&lost)
        || place.is_within(&hidden)
        || place.is_within(&visible)));
    assert!(aliases.contains(&(child, property(keep))));
    assert!(
        aliases
            .iter()
            .all(|(place, representative)| place != representative)
    );
}

#[test]
fn branch_initializer_transfer_applies_captured_clears_aliases_and_facts_only_in_completed_walk() {
    use vlie_hir_queries::{
        InferenceExtras, InferenceResult, InitializerFlow, InnerMember, InnerStep,
    };
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Box\nfun f() { var x:Box?=Box(); var y:Box?=null; var z:Box?=null; val obj=object { init { x=null; y=Box(); z=y } } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 1);
    let db = ctx.db;
    let binding = |name| {
        ctx.bwsm
            .body
            .bindings
            .iter()
            .find(|(_, b)| b.name.as_str() == name)
            .expect("binding")
            .0
    };
    let (x, y, z) = (binding("x"), binding("y"), binding("z"));
    let class = InnerClass::Anonymous(0);
    let owner = ctx.func;
    let member = owner.child(
        db,
        InnerStep {
            class,
            member: InnerMember::ClassInit,
        },
    );
    assert!(
        ctx.captured_mutable_locals
            .initializer_flow(class)
            .is_some()
    );
    let captured = |binding| NarrowTarget::Captured { owner, binding };
    let local = |binding| NarrowTarget::Local(binding);
    let flow = InitializerFlow {
        cleared: Box::new([captured(x)]),
        facts: Box::new([(captured(y), Narrowing::NotNull)]),
        aliases: Box::new([(captured(z), captured(y))]),
    };
    let empty = InferenceResult::empty();
    let result = InferenceResult::new(
        empty.expr_types,
        empty.call_resolutions,
        empty.path_resolutions,
        empty.field_resolutions,
        empty.binding_types,
        vec![],
        InferenceExtras {
            initializer_flow: Some(Box::new(flow)),
            ..Default::default()
        },
    );
    ctx.captured_mutable_locals
        .update_member_types(member, &result);
    let proper = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "Box").expect("Box"),
        vec![],
    );
    let nullable = proper.with_top_nullability(db, Nullability::Nullable);
    ctx.refinements.narrow_target(&local(x), Narrowing::NotNull);
    ctx.stage = vlie_inference_context::InferenceStage::Types;
    class_facts::record::<ControlledWalk>(&mut ctx, class);
    assert_eq!(
        ctx.refinements
            .narrowed_type_target(&local(x), nullable, db),
        proper
    );
    assert_eq!(
        ctx.refinements
            .narrowed_type_target(&local(y), nullable, db),
        nullable
    );
    ctx.stage = vlie_inference_context::InferenceStage::Complete;
    class_facts::record::<ControlledWalk>(&mut ctx, class);
    assert!(ctx.class_facts[&class].contains(&(local(x), Narrowing::NotNull)));
    assert_eq!(
        ctx.refinements
            .narrowed_type_target(&local(x), nullable, db),
        nullable
    );
    assert_eq!(
        ctx.refinements
            .narrowed_type_target(&local(y), nullable, db),
        proper
    );
    assert_eq!(
        ctx.refinements
            .narrowed_type_target(&local(z), nullable, db),
        proper
    );
}

#[test]
fn branch_live_class_record_stops_at_maximum_ancestor_depth() {
    use std::sync::Arc;
    use vlie_hir_queries::{InnerMember, InnerStep};
    use vlie_inference_context::context::LivePclaFrame;
    let body = (0..32).rev().fold(
        "class Limit { fun read()=1 }; Limit()".to_owned(),
        |body, index| format!("class L{index} {{ fun enter() {{ {body} }} }}; L{index}()"),
    );
    let (mut fixture, file) = TestDb::single_kotlin(&format!("fun root() {{ {body} }}"));
    fixture.seal_workspace();
    let db = fixture.db();
    let mut func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(0), 0);
    let mut ancestors = vec![];
    for _ in 0..32 {
        let frame = LivePclaFrame {
            bindings: Default::default(),
            receivers: Default::default(),
            class: InnerClass::Local(0),
            facts: Box::new([]),
            aliases: Box::new([]),
            implicit_params: None,
        };
        ancestors.push((func, Arc::new(frame)));
        func = func.child(
            db,
            InnerStep {
                class: InnerClass::Local(0),
                member: InnerMember::Method(0),
            },
        );
    }
    let mut ctx = InferenceContext::new(
        db,
        func,
        vlie_hir_queries::function_body(db, func),
        vlie_name_resolution::file_import_map(db, file),
    );
    ctx.live_pcla_ancestors = ancestors.into_iter().collect();
    assert_eq!(ctx.bwsm.body.local_classes.len(), 1);
    let call = expression(&ctx, |e| matches!(e, Expr::Call { .. }));
    let id = ctx.pcla.variable(call, 0);
    let open = Type::new(
        db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    ctx.class_implicit_params.insert(
        InnerClass::Local(0),
        ClassImplicitParams {
            read: ImplicitParam::Typed(open),
            calls: Box::new([]),
        },
    );
    ctx.stage = vlie_inference_context::InferenceStage::Types;
    CHILDREN.with(|count| count.set(0));
    class_facts::record::<ControlledWalk>(&mut ctx, InnerClass::Local(0));
    assert_eq!(ctx.live_pcla_ancestors.len(), 32);
    assert_eq!(CHILDREN.with(Cell::get), 0);
    assert_eq!(ctx.pcla.bounds(id).count(), 0);
}

impl<'db> ExprWalk<'db> for ControlledWalk {
    fn infer_expr(_: &mut InferenceContext<'db>, _: ExprId<'db>) -> InferTy<'db> {
        panic!("unexpected expression evaluation")
    }
    fn walk_body(ctx: &mut InferenceContext<'db>) {
        CHILDREN.with(|count| count.set(count.get() + 1));
        let frame = ctx
            .live_pcla_ancestors
            .values()
            .next()
            .expect("live ancestor");
        let param = frame
            .implicit_params
            .as_ref()
            .expect("implicit parameter script")
            .read;
        let ImplicitParam::Typed(ty) = param else {
            panic!("typed parameter")
        };
        let TypeKind::InferVar { id, .. } = ty.kind(ctx.db) else {
            panic!("postponed variable")
        };
        let id = *id;
        let expr = ctx.bwsm.body.body_expr.expect("member body");
        let result = super::int(ctx.db);
        class_facts::assume(ctx);
        assert!(matches!(ctx.enclosing_it,ImplicitParam::Typed(actual) if actual==ty));
        assert!(ctx.pcla.record(
            ctx.db,
            id,
            Bound {
                kind: BoundKind::Lower,
                ty: result,
                source: BoundSource::Receiver
            },
            expr
        ));
    }
    fn retype_poly_argument_in_place(
        _: &mut InferenceContext<'db>,
        _: ExprId<'db>,
        _: Type<'db>,
    ) -> Option<Type<'db>> {
        panic!("unexpected argument attribution")
    }
    fn post_call_args(_: &mut InferenceContext<'db>, _: ExprId<'db>) {
        panic!("unexpected call attribution")
    }
    fn infer_operator_call(
        _: &mut InferenceContext<'db>,
        _: ExprId<'db>,
        _: ExprId<'db>,
        _: ConventionName,
        _: &[ExprId<'db>],
    ) -> Option<InferTy<'db>> {
        panic!("unexpected operator attribution")
    }
    fn infer_kotlin_callable_ref(
        _: &mut InferenceContext<'db>,
        _: ExprId<'db>,
        _: Option<ExprId<'db>>,
        _: Option<&TypeRef>,
        _: &str,
    ) -> InferTy<'db> {
        panic!("unexpected callable reference attribution")
    }
    fn record_implicit_it_at_class(
        ctx: &mut InferenceContext<'db>,
        _: InnerClass,
    ) -> Option<ParameterlessLambda<'db>> {
        ctx.bwsm.body.exprs.iter().find_map(|(id, e)| {
            matches!(e, Expr::Lambda { .. }).then_some(ParameterlessLambda::Own(id))
        })
    }
    fn most_specific_extension_property(
        _: &InferenceContext<'db>,
        _: &[ResolvedName<'db>],
        _: Option<Type<'db>>,
        _: Type<'db>,
    ) -> Option<ResolvedName<'db>> {
        panic!("unexpected property selection")
    }
    fn operator_callback_candidates(
        _: &InferenceContext<'db>,
        _: ExprId<'db>,
        _: &str,
        _: &[ExprId<'db>],
        _: ExprId<'db>,
        _: &InferTy<'db>,
    ) -> CallCandidates<'db> {
        panic!("unexpected callback selection")
    }
    fn narrowings_of(
        ctx: &InferenceContext<'db>,
        _: ExprId<'db>,
    ) -> (
        Vec<(NarrowTarget<'db>, Narrowing<'db>)>,
        Vec<(NarrowTarget<'db>, Narrowing<'db>)>,
    ) {
        let binding = ctx
            .bwsm
            .body
            .bindings
            .iter()
            .find(|(_, b)| b.name.as_str() == "x")
            .expect("script binding")
            .0;
        (
            vec![(NarrowTarget::Local(binding), Narrowing::NotNull)],
            vec![(NarrowTarget::Local(binding), Narrowing::Null)],
        )
    }
}

#[test]
fn branch_class_record_projects_implicit_it_and_walks_open_builder_members_only() {
    let (mut fixture, file) = TestDb::single_kotlin(
        "class Box\nfun f(x:Box?) { build { class Local { fun read()=it; fun other()=it }; Local() } }",
    );
    fixture.seal_workspace();
    let mut ctx = context(&fixture, file, 1);
    let db = ctx.db;
    ctx.stage = vlie_inference_context::InferenceStage::Types;
    CHILDREN.with(|count| count.set(0));
    let class = InnerClass::Local(0);
    let call = expression(
        &ctx,
        |e| matches!(e,Expr::Call{method_name,..} if method_name.as_str()=="build"),
    );
    let literal = expression(&ctx, |e| matches!(e, Expr::Lambda { .. }));
    let own = ParameterlessLambda::Own(literal);
    let x = ctx
        .bwsm
        .body
        .bindings
        .iter()
        .find(|(_, b)| b.name.as_str() == "x")
        .expect("parameter")
        .0;
    let own_it = NarrowTarget::ImplicitIt(own);
    ctx.refinements.narrow_target(&own_it, Narrowing::NotNull);
    ctx.refinements
        .narrow_target(&NarrowTarget::Local(x), Narrowing::NotNull);
    ctx.class_implicit_params.insert(
        class,
        ClassImplicitParams {
            read: ImplicitParam::Typed(int(db)),
            calls: Box::new([]),
        },
    );
    class_facts::record::<ControlledWalk>(&mut ctx, class);
    assert_eq!(CHILDREN.with(Cell::get), 0);
    let facts = &ctx.class_facts[&class];
    assert!(facts.contains(&(
        NarrowTarget::ImplicitIt(ParameterlessLambda::Enclosing),
        Narrowing::NotNull
    )));
    assert!(facts.contains(&(NarrowTarget::Local(x), Narrowing::NotNull)));
    assert!(!facts.iter().any(|(target, _)| target == &own_it));
    let (positive, negative) =
        attribution::operand_attribution::narrowings_of::<ControlledWalk>(&ctx, call);
    assert_eq!(positive, [(NarrowTarget::Local(x), Narrowing::NotNull)]);
    assert_eq!(negative, [(NarrowTarget::Local(x), Narrowing::Null)]);
    let id = ctx.pcla.variable(call, 0);
    let open = Type::new(
        db,
        TypeKind::InferVar {
            id,
            flavour: InferVarFlavour::BuilderReceiver,
        },
        Nullability::NotNull,
    );
    ctx.class_implicit_params.insert(
        class,
        ClassImplicitParams {
            read: ImplicitParam::Typed(open),
            calls: Box::new([]),
        },
    );
    class_facts::record::<ControlledWalk>(&mut ctx, class);
    assert_eq!(CHILDREN.with(Cell::get), 2);
    assert!(
        ctx.pcla
            .bounds(id)
            .any(|b| b.kind == BoundKind::Lower && b.ty == int(db))
    );
    ctx.refinements.clear_target(&own_it);
    ctx.refinements.clear_target(&NarrowTarget::Local(x));
    ctx.class_implicit_params.clear();
    class_facts::record::<ControlledWalk>(&mut ctx, class);
    assert!(!ctx.class_facts.contains_key(&class));
    assert!(!ctx.class_aliases.contains_key(&class));
}
