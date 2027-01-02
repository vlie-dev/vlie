// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use crate::fixture::{context, kotlin};
use vlie_hir_queries::{Expr, PropertyReceiver};
use vlie_inference_receiver_lookup::lexical_receiver_tower::*;
use vlie_inference_receiver_lookup::receiver_scope::{implicit_receivers, receivers_around_class};

#[test]
fn plain_top_level_body_has_no_implicit_receiver() {
    let (fixture, file) = kotlin("fun f() = 1");
    let ctx = context(fixture.db(), file, 0, 0);
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::Literal(_)))
        .unwrap()
        .0;
    assert!(lexical_receivers(&ctx, id).is_empty());
    assert!(member_call_receivers(&ctx, id).is_empty());
    assert!(scoped_receivers_before(&ctx, id, &[]).is_empty());
}

#[test]
fn enclosing_extension_precedes_dispatch_receiver_in_lexical_tower() {
    let (fixture, file) = kotlin("class R\nclass C { fun R.f() = this }");
    let db = fixture.db();
    let ctx = context(db, file, 1, 0);
    let id = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .find(|(_, expr)| matches!(expr, Expr::This { .. }))
        .unwrap()
        .0;
    let tower = lexical_receivers(&ctx, id);
    assert!(tower.len() >= 2);
    assert_eq!(tower[0].id, PropertyReceiver::Extension(ctx.func));
    assert!(matches!(tower[1].id, PropertyReceiver::Dispatch(_)));
    assert!(!tower[0].smart_cast);
    assert!(!tower[1].smart_cast);
    assert_eq!(
        implicit_receivers(&ctx, id),
        tower.iter().map(|receiver| receiver.ty).collect::<Vec<_>>()
    );
}

#[test]
fn local_declaration_stops_receiver_search_before_any_dispatch() {
    use vlie_name_resolution::ResolvedName;
    let (fixture, file) = kotlin("class C { fun f(x: Int) = x }");
    let db = fixture.db();
    let ctx = context(db, file, 0, 0);
    let expr = ctx.bwsm.body.exprs.iter().next().unwrap().0;
    let binding = ctx.bwsm.body.bindings.iter().next().unwrap().0;
    assert!(!lexical_receivers(&ctx, expr).is_empty());
    let found = [ResolvedName::Local(binding)];
    assert!(scoped_receivers_before(&ctx, expr, &found).is_empty());
    assert!(scoped_value_receivers_before(&ctx, expr, &found).is_empty());
}

#[test]
fn smart_cast_receiver_facts_are_keyed_by_receiver_identity() {
    use crate::fixture::applied;
    use vlie_hir_queries::{NarrowTarget, Narrowing};
    let (fixture, file) = kotlin("class R\nfun f() {}");
    let db = fixture.db();
    let mut ctx = context(db, file, 1, 0);
    let id = vlie_declaration_index::resolve_type_id(db, "", "R").unwrap();
    let ty = applied(db, id, &[]);
    let nullable = ty.or_null(db);
    let dispatch = PropertyReceiver::Dispatch(id);
    let extension = PropertyReceiver::Extension(ctx.func);
    assert_eq!(smart_cast_receiver(&ctx, dispatch, nullable), nullable);
    ctx.refinements
        .narrow_target(&NarrowTarget::Receiver(dispatch), Narrowing::NotNull);
    assert_eq!(smart_cast_receiver(&ctx, dispatch, nullable), ty);
    assert_eq!(smart_cast_receiver(&ctx, extension, nullable), nullable);
}

#[test]
fn local_class_reads_live_receiver_around_declaration_scope() {
    use crate::fixture::applied;
    use vlie_hir_queries::{InnerClass, InnerMember, InnerStep, LambdaReceiverEntry};
    use vlie_inference_context::context::{InferenceContext, LivePclaFrame};
    let (fixture, file) = kotlin("class R\nfun f() { run { class Local { fun g() {} } } }");
    let db = fixture.db();
    let outer = context(db, file, 1, 0);
    let child = outer.func.child(
        db,
        InnerStep {
            class: InnerClass::Local(0),
            member: InnerMember::Method(0),
        },
    );
    let mut ctx = InferenceContext::new(
        db,
        child,
        vlie_hir_queries::function_body(db, child),
        outer.file_import_map.clone(),
    );
    let site = vlie_name_resolution::capture_site(db, child).unwrap();
    let scope = site.body.scopes.lambda_scopes(site.scope).next().unwrap();
    let ty = applied(
        db,
        vlie_declaration_index::resolve_type_id(db, "", "R").unwrap(),
        &[],
    );
    assert!(receivers_around_class(&ctx).is_empty());
    ctx.live_pcla_ancestors.insert(
        outer.func,
        std::sync::Arc::new(LivePclaFrame {
            bindings: Default::default(),
            receivers: rustc_hash::FxHashMap::from_iter([(
                scope,
                LambdaReceiverEntry {
                    ty,
                    label: Some("run".into()),
                },
            )]),
            class: site.class,
            facts: Default::default(),
            aliases: Default::default(),
            implicit_params: None,
        }),
    );
    let receivers = receivers_around_class(&ctx);
    assert_eq!(receivers.len(), 1);
    assert_eq!(
        receivers[0].id,
        PropertyReceiver::Lambda {
            owner: outer.func,
            scope
        }
    );
    assert_eq!(receivers[0].ty, ty);
    assert!(receivers[0].from_body_scope && receivers[0].resolves_members);
    assert!(!receivers[0].smart_cast);
}
