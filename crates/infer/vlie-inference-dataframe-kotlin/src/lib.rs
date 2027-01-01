// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The DataFrame compiler plugin's schema refinements for named columns and
//! grouping by existing columns. The schema type is nominal; its arguments
//! are the inferred column element types, and ordinary generic substitution
//! carries them through callbacks and receivers.

mod schema_properties;

pub use schema_properties::schema_properties;

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::FileId;
use vlie_declaration_types::MemberDecl;
use vlie_hir_queries::{Expr, ExprId, MemberId, SchemaColumnSource, SchemaSources};
use vlie_item_tree::Annotation;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, DeclOrigin, FqName, SchemaLocation, TypeId};
use vlie_type_model::constant::Constant;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;

const DATAFRAME: &str = "org.jetbrains.kotlinx.dataframe";
const API: &str = "org.jetbrains.kotlinx.dataframe.api";
const ANNOTATIONS: &str = "org.jetbrains.kotlinx.dataframe.annotations";

/// Whether the compilation enables the DataFrame compiler plugin. The
/// build model may hold its compiler id, Gradle id, or plugin archive path.
pub fn dataframe_enabled(db: &dyn Db, file: FileId) -> bool {
    vlie_salsa::kotlinc_options_of(db, file).is_some_and(|options| {
        options.plugins.iter().any(|plugin| {
            let id = plugin.id.as_str();
            if matches!(
                id,
                "org.jetbrains.kotlin.dataframe" | "org.jetbrains.kotlin.plugin.dataframe"
            ) {
                return true;
            }
            let artifact = id.rsplit(['/', '\\']).next().unwrap_or(id);
            let Some(version) = artifact
                .strip_prefix("kotlin-dataframe-compiler-plugin-")
                .and_then(|artifact| artifact.strip_suffix(".jar"))
            else {
                return false;
            };
            version
                .strip_prefix("embeddable-")
                .unwrap_or(version)
                .starts_with(|ch: char| ch.is_ascii_digit())
        })
    })
}

/// Whether the file being inferred enables the plugin.
pub fn is_configured(ctx: &InferenceContext<'_>) -> bool {
    dataframe_enabled(ctx.db, ctx.file)
}

#[derive(Clone, Copy)]
enum Operation {
    ColumnPairs,
    ListPairs,
    GroupBySelector,
    GroupByNames,
}

/// The plugin operation a resolved API declaration's annotations name.
/// Unsupported interpreters leave the callable's declared result alone.
fn operation<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member: &MemberDecl,
) -> Option<Operation> {
    let fqn = owner.fqn_ref(ctx.db);
    if fqn.package != API {
        return None;
    }
    let declaration = ctx.type_decl(owner);
    let name = declaration
        .kotlin_member(member.member_index)
        .and_then(|info| info.function())
        .map_or(member.name.as_str(), |function| function.name.as_str());
    let annotated = |annotation: &Annotation, name: &str| {
        vlie_type_hierarchy::identity::names_annotation(
            ctx.db,
            owner,
            None,
            annotation,
            ANNOTATIONS,
            name,
        )
    };
    if !member
        .annotations
        .iter()
        .any(|annotation| annotated(annotation, "Refine"))
    {
        return None;
    }
    for annotation in member.annotations.iter() {
        let interpretable = annotated(annotation, "Interpretable");
        let string_api = annotated(annotation, "StringApiInterpretable");
        if !interpretable && !string_api {
            continue;
        }
        let interpreter = annotation.arguments.iter().find_map(|arg| {
            arg.name
                .as_ref()
                .is_none_or(|name| name.as_str() == "interpreter")
                .then_some(arg.string_value.as_deref())
                .flatten()
        });
        return match (name, interpreter, string_api) {
            ("dataFrameOf", Some("DataFrameOfPairs"), false) => Some(Operation::ColumnPairs),
            ("dataFrameOf", Some("DataFrameOf3"), false) => Some(Operation::ListPairs),
            ("groupBy", Some("DataFrameGroupBy"), false) => Some(Operation::GroupBySelector),
            ("groupBy", Some("DataFrameGroupBy"), true) => Some(Operation::GroupByNames),
            _ => None,
        };
    }
    None
}

/// Refine a call only after its ordinary overload has been selected and its
/// arguments typed. The returned schema has no members guessed from later
/// property reads.
pub fn refine_result<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    args: &[ExprId<'db>],
    result: InferTy<'db>,
) -> InferTy<'db> {
    ctx.in_progress.schema_sources.remove(&call);
    if ctx.in_progress.reported_calls.contains(&call) || !is_configured(ctx) {
        return result;
    }
    let InferTy::Resolved(ty) = result else {
        return result;
    };
    let Some((owner, index)) = ctx
        .in_progress
        .call_resolutions
        .get(call)
        .copied()
        .flatten()
    else {
        return InferTy::Resolved(ty);
    };
    let declaration = ctx.type_decl(owner);
    let Some(member) = declaration.member(ctx.db, index) else {
        return InferTy::Resolved(ty);
    };
    let refined = match operation(ctx, owner, &member) {
        Some(Operation::ColumnPairs) => refine_pairs(ctx, call, args, ty, false),
        Some(Operation::ListPairs) => refine_pairs(ctx, call, args, ty, true),
        Some(Operation::GroupBySelector) => refine_grouping(ctx, call, receiver, args, ty, false),
        Some(Operation::GroupByNames) => refine_grouping(ctx, call, receiver, args, ty, true),
        None => None,
    };
    InferTy::Resolved(refined.unwrap_or(ty))
}

fn nominal_is<'db>(
    ctx: &InferenceContext<'db>,
    base: TypeId<'db>,
    package: &str,
    name: &str,
) -> bool {
    let fqn = base.fqn_ref(ctx.db);
    fqn.package == package && fqn.class_path.len() == 1 && fqn.class_path[0] == name
}

fn projected<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    package: &str,
    name: &str,
) -> Option<Type<'db>> {
    let nominal = |ty: Type<'db>| matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if nominal_is(ctx, *base, package, name));
    if nominal(ty) {
        return Some(ty);
    }
    vlie_inference_receiver_lookup::receiver_scope::member_classes(ctx, ty)
        .into_iter()
        .find_map(|class| {
            if nominal(class) {
                Some(class)
            } else {
                vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, class)
                    .iter()
                    .copied()
                    .find(|ty| nominal(*ty))
            }
        })
}

fn element<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Option<Type<'db>> {
    let TypeKind::Applied { args, .. } = ty.kind(ctx.db) else {
        return None;
    };
    let [TypeArg::Invariant(element) | TypeArg::Covariant(element)] = args.as_ref() else {
        return None;
    };
    (!element.has_error(ctx.db) && !element.has_solver_state(ctx.db)).then_some(*element)
}

fn expr_type<'db>(ctx: &mut InferenceContext<'db>, expr: ExprId<'db>) -> Type<'db> {
    ctx.table
        .resolve_completely(ctx.expr_ty(expr), None, ctx.db)
}

fn column_name<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Option<SmolStr> {
    let Constant::String(value) = vlie_name_resolution::constant::kotlin_constant_value_in(
        ctx.db,
        ctx.func,
        &ctx.bwsm,
        ctx.fim(),
        expr,
    )?
    else {
        return None;
    };
    Some(value.text()?.as_str()?.into())
}

/// The selected standard Kotlin `to` call originates a pair. The name is
/// read from the left operand, the element type from the right operand
/// before its widening to the constructor's pair vararg.
fn named_pair<'db>(
    ctx: &InferenceContext<'db>,
    pair: ExprId<'db>,
) -> Option<(ExprId<'db>, ExprId<'db>)> {
    let Expr::Call {
        receiver: Some(name),
        args,
        ..
    } = &ctx.bwsm.body.exprs[pair]
    else {
        return None;
    };
    let [value] = args.as_ref() else { return None };
    let (owner, index) = ctx
        .in_progress
        .call_resolutions
        .get(pair)
        .copied()
        .flatten()?;
    if !nominal_is(ctx, owner, "kotlin", "TuplesKt")
        || ctx.type_decl(owner).member(ctx.db, index)?.name.as_str() != "to"
    {
        return None;
    }
    Some((*name, *value))
}

fn replace_arguments<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    args: Box<[TypeArg<'db>]>,
) -> Type<'db> {
    let TypeKind::Applied { base, outer, .. } = ty.kind(ctx.db) else {
        return ty;
    };
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args,
            outer: *outer,
        },
        ty.nullability(ctx.db),
    )
}

fn schema_type<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    columns: Vec<SmolStr>,
    types: Vec<Type<'db>>,
    sources: Vec<SchemaColumnSource<'db>>,
) -> Option<Type<'db>> {
    if columns.len() > usize::from(u16::MAX) + 1 {
        return None;
    }
    let item = ctx.func.item_loc(ctx.db);
    let location = SchemaLocation {
        file: ctx.func.file(ctx.db),
        top_level: item.map(|loc| loc.top_level),
        nesting: item.map(|loc| loc.nesting.clone()).unwrap_or_default(),
        owner: ctx.func.owner(ctx.db),
        inner: ctx.func.inner(ctx.db).into(),
        call: call.into_raw().into_u32(),
    };
    let base = TypeId::new(
        ctx.db,
        DeclOrigin::Schema {
            location,
            columns: Arc::from(columns),
        },
        FqName::from_segments("", &["<schema>"]),
    );
    ctx.in_progress.schema_sources.insert(
        call,
        SchemaSources {
            schema: base,
            columns: sources.into_boxed_slice(),
        },
    );
    Some(Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            args: types.into_iter().map(TypeArg::Invariant).collect(),
            outer: None,
        },
        Nullability::NotNull,
    ))
}

fn refine_pairs<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    args: &[ExprId<'db>],
    result: Type<'db>,
    list: bool,
) -> Option<Type<'db>> {
    let TypeKind::Applied { base, .. } = result.kind(ctx.db) else {
        return None;
    };
    if !nominal_is(ctx, *base, DATAFRAME, "DataFrame") {
        return None;
    }
    let mut columns = Vec::new();
    let mut seen_columns = FxHashSet::default();
    let mut types = Vec::new();
    let mut sources = Vec::new();
    for &arg in args {
        let (key, value) = named_pair(ctx, arg)?;
        let name = column_name(ctx, key)?;
        if !seen_columns.insert(name.clone()) {
            return None;
        }
        let ty = expr_type(ctx, value);
        let collection = if list {
            projected(ctx, ty, "kotlin.collections", "List")
        } else {
            projected(
                ctx,
                ty,
                "org.jetbrains.kotlinx.dataframe.columns",
                "BaseColumn",
            )
        }?;
        let element = element(ctx, collection)?;
        // A nested data row or frame would generate a group or frame column.
        // This interpreter handles value columns only.
        if projected(ctx, element, DATAFRAME, "DataRow").is_some()
            || projected(ctx, element, DATAFRAME, "DataFrame").is_some()
        {
            return None;
        }
        columns.push(name);
        types.push(element);
        sources.push(SchemaColumnSource::Expression(key));
    }
    let schema = schema_type(ctx, call, columns, types, sources)?;
    Some(replace_arguments(
        ctx,
        result,
        Box::new([TypeArg::Invariant(schema)]),
    ))
}

/// The one schema property returned by a direct, expression-only column
/// selector. Only its resolved generated accessor identifies the column.
fn selected_column<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
    schema: TypeId<'db>,
) -> Option<usize> {
    let lambda = vlie_hir_model::unwrap_annotated_lambda(&ctx.bwsm.body, lambda)?;
    let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        return None;
    };
    let body = ctx.bwsm.body.unannotated(body)?;
    let Expr::Block {
        stmts,
        tail: Some(tail),
        ..
    } = &ctx.bwsm.body.exprs[body]
    else {
        return None;
    };
    if !stmts.is_empty() {
        return None;
    }
    let tail = ctx.bwsm.body.unannotated(*tail)?;
    let (owner, index) = match ctx.in_progress.path_resolutions.get(tail) {
        Some(ResolvedName::Extension {
            receiver,
            member_index,
        }) => (*receiver, *member_index),
        _ => ctx
            .in_progress
            .field_resolutions
            .get(tail)
            .copied()
            .flatten()?,
    };
    (owner == schema && index % 2 == 1).then_some((index / 2) as usize)
}

fn refine_grouping<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    receiver: Option<ExprId<'db>>,
    args: &[ExprId<'db>],
    result: Type<'db>,
    names: bool,
) -> Option<Type<'db>> {
    let TypeKind::Applied { base, .. } = result.kind(ctx.db) else {
        return None;
    };
    if !nominal_is(ctx, *base, API, "GroupBy") {
        return None;
    }
    let receiver = expr_type(ctx, receiver?);
    let source = projected(ctx, receiver, DATAFRAME, "DataFrame")?;
    let schema = element(ctx, source)?;
    let TypeKind::Applied {
        base: schema_id,
        args: types,
        ..
    } = schema.kind(ctx.db)
    else {
        return None;
    };
    let DeclOrigin::Schema { columns, .. } = schema_id.origin_ref(ctx.db) else {
        return None;
    };
    let keys = if names {
        let column_indices: FxHashMap<&str, usize> = columns
            .iter()
            .enumerate()
            .map(|(i, column)| (column.as_str(), i))
            .collect();
        args.iter()
            .map(|arg| {
                let name = column_name(ctx, *arg)?;
                column_indices.get(name.as_str()).copied()
            })
            .collect::<Option<Vec<_>>>()
    } else {
        args.last()
            .and_then(|lambda| selected_column(ctx, *lambda, *schema_id))
            .map(|key| vec![key])
    };
    let Some(keys) = keys else {
        // A dynamic selector does not establish a known key schema.
        return Some(replace_arguments(
            ctx,
            result,
            Box::new([TypeArg::Star, TypeArg::Invariant(schema)]),
        ));
    };
    let mut key_columns = Vec::new();
    let mut seen_keys = FxHashSet::default();
    let mut key_types = Vec::new();
    let mut key_sources = Vec::new();
    for key in keys {
        let column = columns.get(key)?;
        if !seen_keys.insert(column.as_str()) {
            return None;
        }
        key_columns.push(column.clone());
        key_types.push(types.get(key)?.inner()?);
        let index = u32::try_from(key).ok()?.checked_mul(2)?;
        key_sources.push(SchemaColumnSource::Column(MemberId::new(*schema_id, index)));
    }
    let key_schema = schema_type(ctx, call, key_columns, key_types, key_sources)?;
    Some(replace_arguments(
        ctx,
        result,
        Box::new([TypeArg::Invariant(key_schema), TypeArg::Invariant(schema)]),
    ))
}
