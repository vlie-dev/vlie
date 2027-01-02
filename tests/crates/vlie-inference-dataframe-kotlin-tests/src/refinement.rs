// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod column_shapes;
mod grouping;

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_core::Language;
use vlie_hir_queries::{Expr, ExprId, MemberId, SchemaColumnSource};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_dataframe_kotlin::refine_result;
use vlie_salsa::{
    BodyOwner, Compilation, CompilationId, DeclOrigin, FileCompilations, FqName, KotlincOptions,
    SchemaLocation, SourceFile, TypeId,
};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

fn fixture(text: &str) -> (TestDb, SourceFile) {
    configured_fixture(text, true)
}

fn configured_fixture(text: &str, enabled: bool) -> (TestDb, SourceFile) {
    let mut fixture = TestDb::new();
    let files = [
        (
            "Annotations.kt",
            "package org.jetbrains.kotlinx.dataframe.annotations\nannotation class Refine\nannotation class Interpretable(val interpreter: String)\nannotation class StringApiInterpretable(val interpreter: String)",
        ),
        (
            "Frame.kt",
            "package org.jetbrains.kotlinx.dataframe\ninterface DataFrame<out S>\ninterface DataRow<out S>\nclass Value",
        ),
        (
            "Column.kt",
            "package org.jetbrains.kotlinx.dataframe.columns\ninterface BaseColumn<out T>\ninterface Derived<T>: BaseColumn<T>",
        ),
        (
            "Collections.kt",
            "package kotlin.collections\ninterface List<out T>",
        ),
        (
            "Pairs.kt",
            "package kotlin\nclass TuplesKt { fun to(value: Any): Any = value; fun other(value: Any): Any = value }",
        ),
        (
            "Operations.kt",
            "package org.jetbrains.kotlinx.dataframe.api\nimport org.jetbrains.kotlinx.dataframe.annotations.*\nclass Operations { @Refine @Interpretable(interpreter = \"DataFrameOfPairs\") fun dataFrameOf() {}\n @Interpretable(\"DataFrameOfPairs\") fun unrefined() {}\n @Refine @Interpretable(\"Unsupported\") fun unsupported() {}\n @Refine fun missingInterpreter() {}\n @Refine @StringApiInterpretable(\"DataFrameGroupBy\") fun groupBy() {} }\ninterface GroupBy<out K, out G>\nclass ListOperations { @Refine @Interpretable(\"DataFrameOf3\") fun dataFrameOf() {} }\nclass SelectorOperations { @Refine @Interpretable(\"DataFrameGroupBy\") fun groupBy() {} }",
        ),
        (
            "Foreign.kt",
            "package external\nimport org.jetbrains.kotlinx.dataframe.annotations.*\nclass Fake { @Refine @Interpretable(\"DataFrameOfPairs\") fun dataFrameOf() {} }",
        ),
        ("Use.kt", text),
    ];
    let sources: Vec<_> = files
        .iter()
        .map(|(path, text)| fixture.add_file_at(path, text, Language::Kotlin))
        .collect();
    fixture.seal_workspace();
    let mut options = KotlincOptions::default();
    if enabled {
        options.activate_plugin("org.jetbrains.kotlin.dataframe");
    }
    let id = CompilationId {
        module: "test".into(),
        name: "main".into(),
    };
    let compilation = Compilation {
        kotlinc: Some(Arc::new(options)),
        ..Default::default()
    };
    let inputs = FileCompilations::new(
        fixture.db(),
        sources
            .iter()
            .map(|(_, id_file)| (*id_file, id.clone()))
            .collect(),
        BTreeMap::from([(id, compilation)]),
    );
    fixture.db_mut().set_file_compilations(inputs);
    (fixture, sources.last().unwrap().0)
}

fn context<'db>(db: &'db dyn vlie_salsa::Db, source: SourceFile) -> InferenceContext<'db> {
    let function = vlie_hir_queries::file_functions(db, source)[0];
    let body = vlie_hir_queries::function_body(db, function);
    let imports = vlie_name_resolution::file_import_map(db, source);
    InferenceContext::new(db, function, body, imports)
}

fn class<'db>(ctx: &InferenceContext<'db>, package: &str, name: &str) -> TypeId<'db> {
    vlie_declaration_index::resolve_type_id_from(ctx.db, ctx.file, package, name)
        .expect("source type")
}

fn member<'db>(ctx: &InferenceContext<'db>, owner: TypeId<'db>, name: &str) -> (TypeId<'db>, u32) {
    let member = ctx
        .type_decl(owner)
        .members(ctx.db)
        .iter()
        .find(|member| member.name.as_str() == name)
        .expect("source member")
        .member_index;
    (owner, member)
}

fn applied<'db>(
    ctx: &InferenceContext<'db>,
    package: &str,
    name: &str,
    args: Box<[TypeArg<'db>]>,
) -> Type<'db> {
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: class(ctx, package, name),
            args,
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn call<'db>(
    ctx: &InferenceContext<'db>,
    name: &str,
) -> (ExprId<'db>, Option<ExprId<'db>>, Vec<ExprId<'db>>) {
    ctx.bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| match expr {
            Expr::Call {
                method_name,
                receiver,
                args,
                ..
            } if method_name.as_str() == name => Some((id, *receiver, args.to_vec())),
            _ => None,
        })
        .expect("call expression")
}

const DF: &str = "org.jetbrains.kotlinx.dataframe";
const API: &str = "org.jetbrains.kotlinx.dataframe.api";

#[test]
fn pair_refinement_preserves_column_identity_type_and_source() {
    let (fixture, source) = fixture("fun use(column: Any) = dataFrameOf(\"value\" to column)");
    let mut ctx = context(fixture.db(), source);
    let (outer, _, args) = call(&ctx, "dataFrameOf");
    let (pair, key, values) = call(&ctx, "to");
    assert_eq!(args, [pair]);
    let owner = class(&ctx, API, "Operations");
    let target = member(&ctx, owner, "dataFrameOf");
    let pair_target = member(&ctx, class(&ctx, "kotlin", "TuplesKt"), "to");
    let value = applied(&ctx, DF, "Value", Box::new([]));
    let column = applied(
        &ctx,
        "org.jetbrains.kotlinx.dataframe.columns",
        "BaseColumn",
        Box::new([TypeArg::Covariant(value)]),
    );
    let declared = applied(&ctx, DF, "DataFrame", Box::new([TypeArg::Star]));
    ctx.in_progress.call_resolutions.insert(outer, Some(target));
    ctx.in_progress
        .call_resolutions
        .insert(pair, Some(pair_target));
    ctx.in_progress
        .record_expr(values[0], InferTy::Resolved(column));
    let InferTy::Resolved(result) =
        refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(declared))
    else {
        panic!("expected refined type");
    };
    let TypeKind::Applied { args, .. } = result.kind(ctx.db) else {
        panic!("expected frame");
    };
    let [TypeArg::Invariant(schema)] = args.as_ref() else {
        panic!("expected schema argument");
    };
    let TypeKind::Applied { base, args, .. } = schema.kind(ctx.db) else {
        panic!("expected schema");
    };
    let DeclOrigin::Schema { columns, .. } = base.origin_ref(ctx.db) else {
        panic!("expected generated schema");
    };
    assert_eq!(columns.as_ref(), [smol_str::SmolStr::new("value")]);
    assert_eq!(args.as_ref(), [TypeArg::Invariant(value)]);
    let sources = &ctx.in_progress.schema_sources[&outer];
    assert_eq!(sources.schema, *base);
    assert_eq!(
        sources.columns.as_ref(),
        [SchemaColumnSource::Expression(key.unwrap())]
    );
    ctx.in_progress.reported_calls.insert(outer);
    assert_eq!(
        refine_result(&mut ctx, outer, None, &[pair], InferTy::Resolved(declared)),
        InferTy::Resolved(declared)
    );
    assert!(!ctx.in_progress.schema_sources.contains_key(&outer));
    assert_eq!(
        ctx.in_progress.call_resolutions.get(outer),
        Some(&Some(target))
    );
    ctx.in_progress.reported_calls.remove(&outer);
    assert_eq!(
        refine_result(&mut ctx, outer, None, &[pair], InferTy::Resolved(declared)),
        InferTy::Resolved(result)
    );
    assert!(ctx.in_progress.schema_sources.contains_key(&outer));
    // Reattribution invalidates the schema source when overload selection fails.
    ctx.in_progress.call_resolutions.insert(outer, None);
    assert_eq!(
        refine_result(&mut ctx, outer, None, &[pair], InferTy::Resolved(declared)),
        InferTy::Resolved(declared)
    );
    assert!(!ctx.in_progress.schema_sources.contains_key(&outer));
}

#[test]
fn pair_refinement_rejects_unresolved_pairs_and_non_column_values() {
    let (fixture, source) = fixture("fun use(column: Any) = dataFrameOf(\"value\" to column)");
    let mut ctx = context(fixture.db(), source);
    let (outer, _, args) = call(&ctx, "dataFrameOf");
    let (pair, _, values) = call(&ctx, "to");
    let owner = class(&ctx, API, "Operations");
    let target = member(&ctx, owner, "dataFrameOf");
    let declared = applied(&ctx, DF, "DataFrame", Box::new([TypeArg::Star]));
    let value = applied(&ctx, DF, "Value", Box::new([]));
    ctx.in_progress.call_resolutions.insert(outer, Some(target));
    assert_eq!(
        refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(declared)),
        InferTy::Resolved(declared)
    );
    let pair_target = member(&ctx, class(&ctx, "kotlin", "TuplesKt"), "to");
    ctx.in_progress
        .call_resolutions
        .insert(pair, Some(pair_target));
    ctx.in_progress
        .record_expr(values[0], InferTy::Resolved(value));
    assert_eq!(
        refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(declared)),
        InferTy::Resolved(declared)
    );
    assert!(ctx.in_progress.schema_sources.is_empty());
}

#[test]
fn refinement_requires_refine_and_supported_interpreter_annotations() {
    let (fixture, source) = fixture("fun use() = dataFrameOf()");
    let mut ctx = context(fixture.db(), source);
    let (outer, _, args) = call(&ctx, "dataFrameOf");
    let owner = class(&ctx, API, "Operations");
    let declared = applied(&ctx, DF, "DataFrame", Box::new([TypeArg::Star]));
    for name in ["unrefined", "unsupported"] {
        let target = member(&ctx, owner, name);
        ctx.in_progress.call_resolutions.insert(outer, Some(target));
        assert_eq!(
            refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(declared)),
            InferTy::Resolved(declared)
        );
        assert!(!ctx.in_progress.schema_sources.contains_key(&outer));
    }
    let target = member(&ctx, owner, "dataFrameOf");
    ctx.in_progress.call_resolutions.insert(outer, Some(target));
    let other = applied(&ctx, DF, "Value", Box::new([]));
    assert_eq!(
        refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(other)),
        InferTy::Resolved(other)
    );
    let InferTy::Resolved(refined) =
        refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(declared))
    else {
        panic!("empty frame")
    };
    assert_ne!(refined, declared);
    assert!(ctx.in_progress.schema_sources[&outer].columns.is_empty());
}

#[test]
fn duplicate_pair_names_do_not_publish_a_partial_schema() {
    let (fixture, source) =
        fixture("fun use(column: Any) = dataFrameOf(\"x\" to column, \"x\" to column)");
    let mut ctx = context(fixture.db(), source);
    let (outer, _, args) = call(&ctx, "dataFrameOf");
    assert_eq!(args.len(), 2);
    let owner = class(&ctx, API, "Operations");
    let target = member(&ctx, owner, "dataFrameOf");
    let pair_target = member(&ctx, class(&ctx, "kotlin", "TuplesKt"), "to");
    let value = applied(&ctx, DF, "Value", Box::new([]));
    let column = applied(
        &ctx,
        "org.jetbrains.kotlinx.dataframe.columns",
        "BaseColumn",
        Box::new([TypeArg::Invariant(value)]),
    );
    let declared = applied(&ctx, DF, "DataFrame", Box::new([TypeArg::Star]));
    ctx.in_progress.call_resolutions.insert(outer, Some(target));
    for &pair in &args {
        let Expr::Call { args: values, .. } = &ctx.bwsm.body.exprs[pair] else {
            panic!("pair")
        };
        let value = values[0];
        ctx.in_progress
            .call_resolutions
            .insert(pair, Some(pair_target));
        ctx.in_progress
            .record_expr(value, InferTy::Resolved(column));
    }
    assert_eq!(
        refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(declared)),
        InferTy::Resolved(declared)
    );
    assert!(!ctx.in_progress.schema_sources.contains_key(&outer));
}

fn source_schema<'db>(ctx: &InferenceContext<'db>) -> (Type<'db>, TypeId<'db>) {
    let id = TypeId::new(
        ctx.db,
        DeclOrigin::Schema {
            location: SchemaLocation {
                file: ctx.file,
                top_level: Some(0),
                nesting: Box::new([]),
                owner: BodyOwner::Member(0),
                inner: Box::new([]),
                call: 999,
            },
            columns: Arc::from(["first".into(), "second".into()]),
        },
        FqName::from_segments("", &["<schema>"]),
    );
    let value = applied(ctx, DF, "Value", Box::new([]));
    let schema = Type::new(
        ctx.db,
        TypeKind::Applied {
            base: id,
            args: Box::new([
                TypeArg::Invariant(value),
                TypeArg::Invariant(value.or_null(ctx.db)),
            ]),
            outer: None,
        },
        Nullability::NotNull,
    );
    (schema, id)
}

#[test]
fn refinement_requires_compilation_owner_and_existing_member() {
    for enabled in [false, true] {
        let (fixture, source) = configured_fixture("fun use() = dataFrameOf()", enabled);
        let mut ctx = context(fixture.db(), source);
        let (outer, _, args) = call(&ctx, "dataFrameOf");
        let declared = applied(&ctx, DF, "DataFrame", Box::new([TypeArg::Star]));
        let owner = class(&ctx, API, "Operations");
        let selected = member(&ctx, owner, "dataFrameOf");
        ctx.in_progress
            .call_resolutions
            .insert(outer, Some(selected));
        assert_eq!(
            refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(declared))
                != InferTy::Resolved(declared),
            enabled,
        );
        let foreign = member(&ctx, class(&ctx, "external", "Fake"), "dataFrameOf");
        let missing = member(&ctx, owner, "missingInterpreter");
        for target in [foreign, missing, (owner, u32::MAX)] {
            ctx.in_progress.call_resolutions.insert(outer, Some(target));
            assert_eq!(
                refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(declared)),
                InferTy::Resolved(declared)
            );
            assert!(!ctx.in_progress.schema_sources.contains_key(&outer));
        }
    }
}

#[test]
fn named_pair_rejects_nonstandard_resolution_and_incomplete_types() {
    let (fixture, source) = fixture("fun use(column: Any) = dataFrameOf(\"x\" to column)");
    let mut ctx = context(fixture.db(), source);
    let (outer, _, args) = call(&ctx, "dataFrameOf");
    let (pair, _, values) = call(&ctx, "to");
    let owner = class(&ctx, API, "Operations");
    let tuples = class(&ctx, "kotlin", "TuplesKt");
    let selected = member(&ctx, owner, "dataFrameOf");
    let pair_selected = member(&ctx, tuples, "to");
    let nonstandard = member(&ctx, tuples, "other");
    let scalar = applied(&ctx, DF, "Value", Box::new([]));
    let derived = applied(
        &ctx,
        "org.jetbrains.kotlinx.dataframe.columns",
        "Derived",
        Box::new([TypeArg::Invariant(scalar)]),
    );
    let frame = applied(&ctx, DF, "DataFrame", Box::new([TypeArg::Star]));
    ctx.in_progress
        .call_resolutions
        .insert(outer, Some(selected));
    ctx.in_progress
        .call_resolutions
        .insert(pair, Some(pair_selected));
    assert_eq!(
        refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(frame)),
        InferTy::Resolved(frame),
        "untyped right operand"
    );
    ctx.in_progress
        .record_expr(values[0], InferTy::Resolved(derived));
    for target in [nonstandard, selected, (tuples, u32::MAX)] {
        ctx.in_progress.call_resolutions.insert(pair, Some(target));
        assert_eq!(
            refine_result(&mut ctx, outer, None, &args, InferTy::Resolved(frame)),
            InferTy::Resolved(frame)
        );
        assert!(ctx.in_progress.schema_sources.is_empty());
    }
    ctx.in_progress
        .call_resolutions
        .insert(pair, Some(pair_selected));
    let nullable_result = frame.or_null(ctx.db);
    let InferTy::Resolved(refined) = refine_result(
        &mut ctx,
        outer,
        None,
        &args,
        InferTy::Resolved(nullable_result),
    ) else {
        panic!("resolved frame")
    };
    assert_ne!(refined, nullable_result);
    assert_eq!(refined.nullability(ctx.db), Nullability::Nullable);
    let TypeKind::Applied { args, .. } = refined.kind(ctx.db) else {
        panic!("frame")
    };
    let schema = args[0].inner().unwrap();
    let TypeKind::Applied { args, .. } = schema.kind(ctx.db) else {
        panic!("schema")
    };
    assert_eq!(args.as_ref(), [TypeArg::Invariant(scalar)]);
    let error = Type::new_error(ctx.db);
    assert_eq!(
        refine_result(&mut ctx, outer, None, &[pair], InferTy::Resolved(error)),
        InferTy::Resolved(error)
    );
    assert!(!ctx.in_progress.schema_sources.contains_key(&outer));
}
