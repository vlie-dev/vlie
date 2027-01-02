// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn list_pair_refinement_accepts_only_known_scalar_elements() {
    let (fixture, source) = fixture("fun use(column: Any) = dataFrameOf(\"x\" to column)");
    let mut ctx = context(fixture.db(), source);
    let (outer, _, args) = call(&ctx, "dataFrameOf");
    let (pair, _, values) = call(&ctx, "to");
    let target = member(&ctx, class(&ctx, API, "ListOperations"), "dataFrameOf");
    let pair_target = member(&ctx, class(&ctx, "kotlin", "TuplesKt"), "to");
    let scalar = applied(&ctx, DF, "Value", Box::new([]));
    let nested = applied(&ctx, DF, "DataRow", Box::new([TypeArg::Star]));
    let declared = applied(&ctx, DF, "DataFrame", Box::new([TypeArg::Star]));
    ctx.in_progress.call_resolutions.insert(outer, Some(target));
    ctx.in_progress
        .call_resolutions
        .insert(pair, Some(pair_target));
    for (argument, valid) in [
        (TypeArg::Invariant(scalar), true),
        (TypeArg::Covariant(scalar), true),
        (TypeArg::Star, false),
        (TypeArg::Contravariant(scalar), false),
        (TypeArg::Invariant(nested), false),
        (TypeArg::Invariant(Type::new_error(ctx.db)), false),
    ] {
        let list = applied(
            &ctx,
            "kotlin.collections",
            "List",
            Box::new([argument.clone()]),
        );
        ctx.in_progress
            .record_expr(values[0], InferTy::Resolved(list));
        let actual = refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(declared));
        if valid {
            assert_ne!(actual, InferTy::Resolved(declared), "{argument:?}");
            assert!(
                ctx.in_progress.schema_sources.contains_key(&outer),
                "{argument:?}"
            );
        } else {
            assert_eq!(actual, InferTy::Resolved(declared), "{argument:?}");
            assert!(
                !ctx.in_progress.schema_sources.contains_key(&outer),
                "{argument:?}"
            );
        }
    }
}

#[test]
fn pair_shape_and_constant_name_gate_schema_construction() {
    for (expression, valid) in [
        ("column", false),
        ("to(column)", false),
        ("\"x\".to(column, column)", false),
        ("123 to column", false),
        ("key to column", false),
        ("(\"a\" + \"b\") to column", true),
    ] {
        let (fixture, source) = fixture(&format!(
            "fun use(column: Any, key: String) = dataFrameOf({expression})"
        ));
        let mut ctx = context(fixture.db(), source);
        let (outer, _, args) = call(&ctx, "dataFrameOf");
        let target = member(&ctx, class(&ctx, API, "Operations"), "dataFrameOf");
        let pair_target = member(&ctx, class(&ctx, "kotlin", "TuplesKt"), "to");
        let frame = applied(&ctx, DF, "DataFrame", Box::new([TypeArg::Star]));
        let value = applied(&ctx, DF, "Value", Box::new([]));
        let column = applied(
            &ctx,
            "org.jetbrains.kotlinx.dataframe.columns",
            "BaseColumn",
            Box::new([TypeArg::Invariant(value)]),
        );
        ctx.in_progress.call_resolutions.insert(outer, Some(target));
        if let Expr::Call { args: values, .. } = &ctx.bwsm.body.exprs[args[0]] {
            let values = values.to_vec();
            ctx.in_progress
                .call_resolutions
                .insert(args[0], Some(pair_target));
            for value in values {
                ctx.in_progress
                    .record_expr(value, InferTy::Resolved(column));
            }
        }
        let actual = refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(frame));
        assert_eq!(actual != InferTy::Resolved(frame), valid, "{expression}");
        assert_eq!(
            ctx.in_progress.schema_sources.contains_key(&outer),
            valid,
            "{expression}"
        );
    }
}

#[test]
fn column_pairs_reject_incomplete_projections_and_nested_frames() {
    let (fixture, source) = fixture("fun use(column: Any) = dataFrameOf(\"x\" to column)");
    let mut ctx = context(fixture.db(), source);
    let (outer, _, args) = call(&ctx, "dataFrameOf");
    let (pair, _, values) = call(&ctx, "to");
    let target = member(&ctx, class(&ctx, API, "Operations"), "dataFrameOf");
    let pair_target = member(&ctx, class(&ctx, "kotlin", "TuplesKt"), "to");
    let value = applied(&ctx, DF, "Value", Box::new([]));
    let frame = applied(&ctx, DF, "DataFrame", Box::new([TypeArg::Star]));
    let row = applied(&ctx, DF, "DataRow", Box::new([TypeArg::Star]));
    ctx.in_progress.call_resolutions.insert(outer, Some(target));
    ctx.in_progress
        .call_resolutions
        .insert(pair, Some(pair_target));
    for (projection, valid) in [
        (vec![TypeArg::Invariant(value)], true),
        (vec![TypeArg::Invariant(frame)], false),
        (vec![TypeArg::Invariant(row)], false),
        (vec![TypeArg::Star], false),
        (vec![TypeArg::Contravariant(value)], false),
        (vec![], false),
    ] {
        let column = applied(
            &ctx,
            "org.jetbrains.kotlinx.dataframe.columns",
            "BaseColumn",
            projection.clone().into_boxed_slice(),
        );
        ctx.in_progress
            .record_expr(values[0], InferTy::Resolved(column));
        assert_eq!(
            refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(frame))
                != InferTy::Resolved(frame),
            valid,
            "{projection:?}"
        );
        assert_eq!(
            ctx.in_progress.schema_sources.contains_key(&outer),
            valid,
            "{projection:?}"
        );
    }
}

#[test]
fn column_element_projects_flexible_and_captured_receiver_types() {
    use vlie_type_model::{CaptureBounds, CaptureSite};
    let (fixture, source) = fixture("fun use(column: Any) = dataFrameOf(\"x\" to column)");
    let mut ctx = context(fixture.db(), source);
    let (outer, _, args) = call(&ctx, "dataFrameOf");
    let (pair, _, values) = call(&ctx, "to");
    let target = member(&ctx, class(&ctx, API, "Operations"), "dataFrameOf");
    let pair_target = member(&ctx, class(&ctx, "kotlin", "TuplesKt"), "to");
    let scalar = applied(&ctx, DF, "Value", Box::new([]));
    let frame = applied(&ctx, DF, "DataFrame", Box::new([TypeArg::Star]));
    let column = applied(
        &ctx,
        "org.jetbrains.kotlinx.dataframe.columns",
        "BaseColumn",
        Box::new([TypeArg::Invariant(scalar)]),
    );
    let flexible = Type::new(
        ctx.db,
        TypeKind::Flexible {
            lower: column,
            upper: column.or_null(ctx.db),
        },
        Nullability::Unknown,
    );
    let captured = Type::capture_group(
        ctx.db,
        class(
            &ctx,
            "org.jetbrains.kotlinx.dataframe.columns",
            "BaseColumn",
        ),
        CaptureSite::Receiver,
        &[CaptureBounds {
            index: 0,
            upper: column,
            lower: None,
        }],
        Nullability::NotNull,
    )[0];
    ctx.in_progress.call_resolutions.insert(outer, Some(target));
    ctx.in_progress
        .call_resolutions
        .insert(pair, Some(pair_target));
    for projected in [column, flexible, captured] {
        ctx.in_progress
            .record_expr(values[0], InferTy::Resolved(projected));
        let InferTy::Resolved(refined) =
            refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(frame))
        else {
            panic!("resolved frame")
        };
        let TypeKind::Applied { args, .. } = refined.kind(ctx.db) else {
            panic!("frame")
        };
        let schema = args[0].inner().expect("projected schema");
        let TypeKind::Applied { args, .. } = schema.kind(ctx.db) else {
            panic!("schema")
        };
        assert_eq!(args.as_ref(), [TypeArg::Invariant(scalar)]);
    }
}

#[test]
fn schema_column_count_at_type_parameter_index_limit() {
    use vlie_hir_queries::{Literal, LiteralKind};
    let (fixture, source) = fixture("fun use(column: Any) = dataFrameOf(\"x\" to column)");
    let mut ctx = context(fixture.db(), source);
    let (outer, _, _) = call(&ctx, "dataFrameOf");
    let (pair, _, values) = call(&ctx, "to");
    let target = member(&ctx, class(&ctx, API, "Operations"), "dataFrameOf");
    let pair_target = member(&ctx, class(&ctx, "kotlin", "TuplesKt"), "to");
    let scalar = applied(&ctx, DF, "Value", Box::new([]));
    let frame = applied(&ctx, DF, "DataFrame", Box::new([TypeArg::Star]));
    let column = applied(
        &ctx,
        "org.jetbrains.kotlinx.dataframe.columns",
        "BaseColumn",
        Box::new([TypeArg::Invariant(scalar)]),
    );
    ctx.in_progress.call_resolutions.insert(outer, Some(target));
    ctx.in_progress
        .record_expr(values[0], InferTy::Resolved(column));

    // Generate the valid HIR input directly. Parsing tens of thousands of
    // repeated pairs would exercise the parser instead of the schema limit.
    let limit = usize::from(u16::MAX) + 1;
    let template = ctx.bwsm.body.exprs[pair].clone();
    let mut pairs = Vec::with_capacity(limit + 1);
    let body = &mut Arc::make_mut(&mut ctx.bwsm).body;
    for index in 0..=limit {
        let name = body.exprs.alloc(Expr::Literal(Literal {
            kind: LiteralKind::String(format!("column_{index}").into()),
        }));
        let mut expression = template.clone();
        let Expr::Call { receiver, .. } = &mut expression else {
            panic!("pair call")
        };
        *receiver = Some(name);
        let id = body.exprs.alloc(expression);
        pairs.push(id);
        ctx.in_progress
            .call_resolutions
            .insert(id, Some(pair_target));
    }

    let InferTy::Resolved(refined) = refine_result(
        &mut ctx,
        outer,
        None,
        &pairs[..limit],
        InferTy::Resolved(frame),
    ) else {
        panic!("frame")
    };
    let TypeKind::Applied { args, .. } = refined.kind(ctx.db) else {
        panic!("frame")
    };
    let schema = args[0].inner().unwrap();
    let TypeKind::Applied { args, .. } = schema.kind(ctx.db) else {
        panic!("schema")
    };
    assert_eq!(args.len(), limit);
    assert_eq!(args.last(), Some(&TypeArg::Invariant(scalar)));
    assert_eq!(ctx.in_progress.schema_sources[&outer].columns.len(), limit);

    assert_eq!(
        refine_result(&mut ctx, outer, None, &pairs, InferTy::Resolved(frame)),
        InferTy::Resolved(frame)
    );
    assert!(!ctx.in_progress.schema_sources.contains_key(&outer));
}
