// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn group_by_names_preserves_group_schema_and_links_key_to_original_column() {
    let (fixture, source) = fixture("fun use(frame: Any) = frame.groupBy(\"second\", \"first\")");
    let mut ctx = context(fixture.db(), source);
    let (outer, receiver, args) = call(&ctx, "groupBy");
    let target = member(&ctx, class(&ctx, API, "Operations"), "groupBy");
    let (schema, id) = source_schema(&ctx);
    let frame = applied(
        &ctx,
        DF,
        "DataFrame",
        Box::new([TypeArg::Invariant(schema)]),
    );
    let declared = applied(
        &ctx,
        API,
        "GroupBy",
        Box::new([TypeArg::Star, TypeArg::Star]),
    );
    ctx.in_progress.call_resolutions.insert(outer, Some(target));
    ctx.in_progress
        .record_expr(receiver.unwrap(), InferTy::Resolved(frame));
    let InferTy::Resolved(result) = refine_result(
        &mut ctx,
        outer,
        receiver,
        &args,
        InferTy::Resolved(declared),
    ) else {
        panic!("group result")
    };
    let TypeKind::Applied { args, .. } = result.kind(ctx.db) else {
        panic!("group")
    };
    let [TypeArg::Invariant(key), TypeArg::Invariant(group)] = args.as_ref() else {
        panic!("schemas")
    };
    assert_eq!(*group, schema);
    let TypeKind::Applied { base, args, .. } = key.kind(ctx.db) else {
        panic!("key schema")
    };
    let DeclOrigin::Schema { columns, .. } = base.origin_ref(ctx.db) else {
        panic!("generated schema")
    };
    assert_eq!(
        columns.as_ref(),
        [
            smol_str::SmolStr::new("second"),
            smol_str::SmolStr::new("first")
        ]
    );
    assert_eq!(
        args[0].inner().unwrap().nullability(ctx.db),
        Nullability::Nullable
    );
    assert_eq!(
        args[1].inner().unwrap().nullability(ctx.db),
        Nullability::NotNull
    );
    assert_eq!(
        ctx.in_progress.schema_sources[&outer].columns.as_ref(),
        [
            SchemaColumnSource::Column(MemberId::new(id, 2)),
            SchemaColumnSource::Column(MemberId::new(id, 0))
        ]
    );
}

#[test]
fn dynamic_group_key_leaves_unknown_key_schema_but_keeps_group_schema() {
    let (fixture, source) = fixture("fun use(frame: Any, key: String) = frame.groupBy(key)");
    let mut ctx = context(fixture.db(), source);
    let (outer, receiver, args) = call(&ctx, "groupBy");
    let target = member(&ctx, class(&ctx, API, "Operations"), "groupBy");
    let (schema, _) = source_schema(&ctx);
    let frame = applied(
        &ctx,
        DF,
        "DataFrame",
        Box::new([TypeArg::Invariant(schema)]),
    );
    let declared = applied(
        &ctx,
        API,
        "GroupBy",
        Box::new([TypeArg::Star, TypeArg::Star]),
    );
    let expected = applied(
        &ctx,
        API,
        "GroupBy",
        Box::new([TypeArg::Star, TypeArg::Invariant(schema)]),
    );
    ctx.in_progress.call_resolutions.insert(outer, Some(target));
    ctx.in_progress
        .record_expr(receiver.unwrap(), InferTy::Resolved(frame));
    assert_eq!(
        refine_result(
            &mut ctx,
            outer,
            receiver,
            &args,
            InferTy::Resolved(declared)
        ),
        InferTy::Resolved(expected)
    );
    assert!(!ctx.in_progress.schema_sources.contains_key(&outer));
    assert_eq!(
        refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(declared)),
        InferTy::Resolved(declared)
    );
}

#[test]
fn group_by_selector_requires_the_generated_column_accessor_identity() {
    let (fixture, source) = fixture("fun use(frame: Any) = frame.groupBy { second }");
    let mut ctx = context(fixture.db(), source);
    let (outer, receiver, args) = call(&ctx, "groupBy");
    let target = member(&ctx, class(&ctx, API, "SelectorOperations"), "groupBy");
    let (schema, id) = source_schema(&ctx);
    let frame = applied(
        &ctx,
        DF,
        "DataFrame",
        Box::new([TypeArg::Invariant(schema)]),
    );
    let declared = applied(
        &ctx,
        API,
        "GroupBy",
        Box::new([TypeArg::Star, TypeArg::Star]),
    );
    let unknown = applied(
        &ctx,
        API,
        "GroupBy",
        Box::new([TypeArg::Star, TypeArg::Invariant(schema)]),
    );
    ctx.in_progress.call_resolutions.insert(outer, Some(target));
    ctx.in_progress
        .record_expr(receiver.unwrap(), InferTy::Resolved(frame));
    let [lambda] = args.as_slice() else {
        panic!("one lambda")
    };
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[*lambda] else {
        panic!("lambda")
    };
    let Expr::Block {
        tail: Some(tail), ..
    } = ctx.bwsm.body.exprs[body]
    else {
        panic!("selector body")
    };
    for index in [2, 3] {
        ctx.in_progress.path_resolutions.insert(
            tail,
            vlie_name_resolution::ResolvedName::Extension {
                receiver: id,
                member_index: index,
            },
        );
        let actual = refine_result(
            &mut ctx,
            outer,
            receiver,
            &args,
            InferTy::Resolved(declared),
        );
        if index == 2 {
            assert_eq!(actual, InferTy::Resolved(unknown));
            assert!(!ctx.in_progress.schema_sources.contains_key(&outer));
        } else {
            assert_ne!(actual, InferTy::Resolved(unknown));
            assert_eq!(
                ctx.in_progress.schema_sources[&outer].columns.as_ref(),
                [SchemaColumnSource::Column(MemberId::new(id, 2))]
            );
        }
    }
}

#[test]
fn grouping_requires_projected_generated_schema_and_valid_keys() {
    for (keys, expectation) in [
        ("", 2),
        ("\"missing\"", 1),
        ("\"first\", \"first\"", 0),
        ("\"first\"", 2),
    ] {
        let (fixture, source) = fixture(&format!("fun use(frame: Any) = frame.groupBy({keys})"));
        let mut ctx = context(fixture.db(), source);
        let (outer, receiver, args) = call(&ctx, "groupBy");
        let target = member(&ctx, class(&ctx, API, "Operations"), "groupBy");
        let (schema, _) = source_schema(&ctx);
        let scalar = applied(&ctx, DF, "Value", Box::new([]));
        let frame = applied(
            &ctx,
            DF,
            "DataFrame",
            Box::new([TypeArg::Invariant(schema)]),
        );
        let declared = applied(
            &ctx,
            API,
            "GroupBy",
            Box::new([TypeArg::Star, TypeArg::Star]),
        );
        let group_only = applied(
            &ctx,
            API,
            "GroupBy",
            Box::new([TypeArg::Star, TypeArg::Invariant(schema)]),
        );
        ctx.in_progress.call_resolutions.insert(outer, Some(target));
        let receiver = receiver.unwrap();
        for ty in [
            scalar,
            applied(&ctx, DF, "DataFrame", Box::new([TypeArg::Star])),
            applied(
                &ctx,
                DF,
                "DataFrame",
                Box::new([TypeArg::Invariant(scalar)]),
            ),
        ] {
            ctx.in_progress.record_expr(receiver, InferTy::Resolved(ty));
            assert_eq!(
                refine_result(
                    &mut ctx,
                    outer,
                    Some(receiver),
                    &args,
                    InferTy::Resolved(declared)
                ),
                InferTy::Resolved(declared)
            );
            assert!(!ctx.in_progress.schema_sources.contains_key(&outer));
        }
        ctx.in_progress
            .record_expr(receiver, InferTy::Resolved(frame));
        assert_eq!(
            refine_result(
                &mut ctx,
                outer,
                Some(receiver),
                &args,
                InferTy::Resolved(scalar)
            ),
            InferTy::Resolved(scalar)
        );
        let actual = refine_result(
            &mut ctx,
            outer,
            Some(receiver),
            &args,
            InferTy::Resolved(declared),
        );
        match expectation {
            0 => assert_eq!(actual, InferTy::Resolved(declared)),
            1 => assert_eq!(actual, InferTy::Resolved(group_only)),
            _ => {
                assert_ne!(actual, InferTy::Resolved(declared));
                assert_ne!(actual, InferTy::Resolved(group_only));
                assert_eq!(
                    ctx.in_progress.schema_sources[&outer].columns.len(),
                    args.len()
                );
            }
        }
        assert_eq!(
            ctx.in_progress.schema_sources.contains_key(&outer),
            expectation == 2
        );
    }
}

#[test]
fn group_selector_checks_field_identity_tail_and_statement_shape() {
    for (source, valid_lambda) in [
        ("fun use(frame: Any) = frame.groupBy { second }", true),
        (
            "fun use(frame: Any) = frame.groupBy { val x = 1; second }",
            false,
        ),
        ("fun use(frame: Any) = frame.groupBy { }", false),
        ("fun use(frame: Any) = frame.groupBy(second)", false),
        ("fun use(frame: Any) = frame.groupBy()", false),
    ] {
        let (fixture, source) = fixture(source);
        let mut ctx = context(fixture.db(), source);
        let (outer, receiver, args) = call(&ctx, "groupBy");
        let target = member(&ctx, class(&ctx, API, "SelectorOperations"), "groupBy");
        let (schema, id) = source_schema(&ctx);
        let frame = applied(
            &ctx,
            DF,
            "DataFrame",
            Box::new([TypeArg::Invariant(schema)]),
        );
        let declared = applied(
            &ctx,
            API,
            "GroupBy",
            Box::new([TypeArg::Star, TypeArg::Star]),
        );
        let group_only = applied(
            &ctx,
            API,
            "GroupBy",
            Box::new([TypeArg::Star, TypeArg::Invariant(schema)]),
        );
        ctx.in_progress.call_resolutions.insert(outer, Some(target));
        ctx.in_progress
            .record_expr(receiver.unwrap(), InferTy::Resolved(frame));
        assert_eq!(
            refine_result(
                &mut ctx,
                outer,
                receiver,
                &args,
                InferTy::Resolved(declared)
            ),
            InferTy::Resolved(group_only)
        );
        if valid_lambda {
            let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[args[0]] else {
                panic!("lambda")
            };
            let Expr::Block {
                tail: Some(tail), ..
            } = ctx.bwsm.body.exprs[body]
            else {
                panic!("tail")
            };
            let foreign = target.0;
            for (selection, expected) in [
                (Some((foreign, 3)), group_only),
                (Some((id, 2)), group_only),
                (Some((id, 5)), declared),
                (None, group_only),
            ] {
                ctx.in_progress.field_resolutions.insert(tail, selection);
                assert_eq!(
                    refine_result(
                        &mut ctx,
                        outer,
                        receiver,
                        &args,
                        InferTy::Resolved(declared)
                    ),
                    InferTy::Resolved(expected)
                );
                assert!(!ctx.in_progress.schema_sources.contains_key(&outer));
            }
            ctx.in_progress
                .field_resolutions
                .insert(tail, Some((id, 3)));
            assert_ne!(
                refine_result(
                    &mut ctx,
                    outer,
                    receiver,
                    &args,
                    InferTy::Resolved(declared)
                ),
                InferTy::Resolved(group_only)
            );
            assert_eq!(
                ctx.in_progress.schema_sources[&outer].columns.as_ref(),
                [SchemaColumnSource::Column(MemberId::new(id, 2))]
            );
        }
    }
}

#[test]
fn grouping_rejects_missing_or_unreadable_selected_schema_value() {
    let (fixture, source) = fixture("fun use(frame: Any) = frame.groupBy(\"second\")");
    let mut ctx = context(fixture.db(), source);
    let (outer, receiver, args) = call(&ctx, "groupBy");
    let target = member(&ctx, class(&ctx, API, "Operations"), "groupBy");
    let (_, schema_id) = source_schema(&ctx);
    let scalar = applied(&ctx, DF, "Value", Box::new([]));
    let declared = applied(
        &ctx,
        API,
        "GroupBy",
        Box::new([TypeArg::Star, TypeArg::Star]),
    );
    ctx.in_progress.call_resolutions.insert(outer, Some(target));
    for values in [
        vec![TypeArg::Invariant(scalar)],
        vec![TypeArg::Invariant(scalar), TypeArg::Star],
    ] {
        let incomplete = Type::new(
            ctx.db,
            TypeKind::Applied {
                base: schema_id,
                args: values.into_boxed_slice(),
                outer: None,
            },
            Nullability::NotNull,
        );
        let frame = applied(
            &ctx,
            DF,
            "DataFrame",
            Box::new([TypeArg::Invariant(incomplete)]),
        );
        ctx.in_progress
            .record_expr(receiver.unwrap(), InferTy::Resolved(frame));
        assert_eq!(
            refine_result(
                &mut ctx,
                outer,
                receiver,
                &args,
                InferTy::Resolved(declared)
            ),
            InferTy::Resolved(declared)
        );
        assert!(!ctx.in_progress.schema_sources.contains_key(&outer));
    }
}
