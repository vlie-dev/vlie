// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One row for each table a snapshot saves: how to reach the table, and the
//! two different values the tests record in it.

use std::sync::Arc;

use la_arena::ArenaMap;
use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_binary_declarations::InvocationKind;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{ExprId, NarrowTarget, Narrowing, SchemaSources, TypeName};
use vlie_inference_context::context::{
    CallContractNarrowings, CallableRefMeta, InferenceContext, Invocation, KotlinInvocationFact,
    PendingLocalSmartcast, SmartcastDemand, UnstableSmartcast, UnstableTypeTest,
};
use vlie_inference_context::refinements::LocalRead;
use vlie_inference_context::state::NestedCall;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{InferTy, PrimitiveType, Type};

use super::site;
use crate::support::binding;

/// A table of the context keyed by expression. A set holds `()`.
trait Table<'db> {
    type Value;

    fn put(&mut self, expr: ExprId<'db>, value: Self::Value);
    fn take(&mut self, expr: ExprId<'db>);
    fn value(&self, expr: ExprId<'db>) -> Option<&Self::Value>;
}

impl<'db, V> Table<'db> for ArenaMap<ExprId<'db>, V> {
    type Value = V;

    fn put(&mut self, expr: ExprId<'db>, value: V) {
        self.insert(expr, value);
    }

    fn take(&mut self, expr: ExprId<'db>) {
        self.remove(expr);
    }

    fn value(&self, expr: ExprId<'db>) -> Option<&V> {
        self.get(expr)
    }
}

impl<'db, V> Table<'db> for FxHashMap<ExprId<'db>, V> {
    type Value = V;

    fn put(&mut self, expr: ExprId<'db>, value: V) {
        self.insert(expr, value);
    }

    fn take(&mut self, expr: ExprId<'db>) {
        self.remove(&expr);
    }

    fn value(&self, expr: ExprId<'db>) -> Option<&V> {
        self.get(&expr)
    }
}

impl<'db> Table<'db> for FxHashSet<ExprId<'db>> {
    type Value = ();

    fn put(&mut self, expr: ExprId<'db>, (): ()) {
        self.insert(expr);
    }

    fn take(&mut self, expr: ExprId<'db>) {
        self.remove(&expr);
    }

    fn value(&self, expr: ExprId<'db>) -> Option<&()> {
        self.contains(&expr).then_some(&())
    }
}

/// Which of a row's two values: the one an earlier attribution left, or the
/// one the speculative attempt records.
#[derive(Copy, Clone)]
pub enum By {
    Earlier,
    Attempt,
}

type Write<'db> = Box<dyn Fn(&mut InferenceContext<'db>, ExprId<'db>, By) + 'db>;
type Erase<'db> = Box<dyn Fn(&mut InferenceContext<'db>, ExprId<'db>) + 'db>;
type Read<'db> = Box<dyn Fn(&mut InferenceContext<'db>, ExprId<'db>) -> Option<String> + 'db>;

/// One saved table.
pub struct Row<'db> {
    pub name: &'static str,
    pub write: Write<'db>,
    pub erase: Erase<'db>,
    /// The whole entry of an expression, written out.
    pub read: Read<'db>,
    earlier: String,
    attempt: String,
}

impl Row<'_> {
    /// What `read` gives for the value `by` recorded.
    pub fn shown(&self, by: By) -> Option<String> {
        Some(match by {
            By::Earlier => self.earlier.clone(),
            By::Attempt => self.attempt.clone(),
        })
    }
}

/// The row of `table`, which holds `earlier` and then `attempt`, each written
/// out by `show`.
fn row_shown<'db, T: Table<'db, Value: Clone + 'db> + 'db>(
    name: &'static str,
    table: impl for<'a> Fn(&'a mut InferenceContext<'db>) -> &'a mut T + Copy + 'db,
    earlier: T::Value,
    attempt: T::Value,
    show: fn(&T::Value) -> String,
) -> Row<'db> {
    Row {
        name,
        earlier: show(&earlier),
        attempt: show(&attempt),
        write: Box::new(move |ctx, expr, by| {
            let value = match by {
                By::Earlier => &earlier,
                By::Attempt => &attempt,
            };
            table(ctx).put(expr, value.clone());
        }),
        erase: Box::new(move |ctx, expr| table(ctx).take(expr)),
        read: Box::new(move |ctx, expr| table(ctx).value(expr).map(show)),
    }
}

/// The row of a table whose values write themselves out.
fn row<'db, T: Table<'db, Value: Clone + std::fmt::Debug + 'db> + 'db>(
    name: &'static str,
    table: impl for<'a> Fn(&'a mut InferenceContext<'db>) -> &'a mut T + Copy + 'db,
    earlier: T::Value,
    attempt: T::Value,
) -> Row<'db> {
    row_shown(name, table, earlier, attempt, |value| format!("{value:?}"))
}

/// The row of a set.
fn set<'db>(
    name: &'static str,
    table: impl for<'a> Fn(&'a mut InferenceContext<'db>) -> &'a mut FxHashSet<ExprId<'db>> + Copy + 'db,
) -> Row<'db> {
    row(name, table, (), ())
}

/// The parts the values are made of. Each has an `earlier` and an `attempt`
/// variant, which differ in every field.
struct Parts<'db> {
    owner: TypeId<'db>,
    int: Type<'db>,
    long: Type<'db>,
}

fn parts<'db>(ctx: &InferenceContext<'db>) -> Parts<'db> {
    let name = FqName::new(SmolStr::default(), Box::new([SmolStr::new_static("C")]));
    Parts {
        owner: TypeId::new(ctx.db, DeclOrigin::Source(ctx.file), name),
        int: Type::new_primitive(ctx.db, PrimitiveType::Int),
        long: Type::new_primitive(ctx.db, PrimitiveType::Long),
    }
}

/// Every table that [`try_call_attribution`] saves, for a body of
/// `site_source`.
///
/// [`try_call_attribution`]: vlie_inference_call_snapshots::call_snapshot::try_call_attribution
pub fn rows<'db>(ctx: &InferenceContext<'db>) -> Vec<Row<'db>> {
    let mut rows = type_rows(ctx);
    rows.extend(resolution_rows(ctx));
    rows.extend(smart_cast_rows(ctx));
    rows.extend(call_rows(ctx));
    rows.extend(closure_rows());
    rows.extend(postponed_rows(ctx));
    rows
}

fn type_rows<'db>(ctx: &InferenceContext<'db>) -> Vec<Row<'db>> {
    let Parts { owner, int, long } = parts(ctx);
    vec![
        row(
            "expr_tys",
            |ctx| &mut ctx.in_progress.expr_tys,
            InferTy::Resolved(int),
            InferTy::Resolved(long),
        ),
        row(
            "contextual_integer_types",
            |ctx| &mut ctx.in_progress.contextual_integer_types,
            int,
            long,
        ),
        row(
            "dispatch_receivers",
            |ctx| &mut ctx.in_progress.dispatch_receivers,
            int,
            long,
        ),
        row(
            "dispatch_receiver_types",
            |ctx| &mut ctx.in_progress.dispatch_receiver_types,
            int,
            long,
        ),
        row(
            "assignment_targets",
            |ctx| &mut ctx.in_progress.assignment_targets,
            int,
            long,
        ),
        row(
            "type_names",
            |ctx| &mut ctx.in_progress.type_names,
            TypeName::Type(owner),
            TypeName::ClassLiteral(owner),
        ),
        row(
            "captured_results",
            |ctx| &mut ctx.captured_results,
            int,
            long,
        ),
        row("lambda_targets", |ctx| &mut ctx.lambda_targets, int, long),
        row(
            "intrinsic_signatures",
            |ctx| &mut ctx.intrinsic_signatures,
            int,
            long,
        ),
        row(
            "sam_conversions",
            |ctx| &mut ctx.sam_conversions,
            (int, long),
            (long, int),
        ),
    ]
}

fn resolution_rows<'db>(ctx: &InferenceContext<'db>) -> Vec<Row<'db>> {
    let Parts { owner, int, long } = parts(ctx);
    let argument = site(ctx).argument;
    let member = |member_index| ResolvedName::Member {
        owner,
        member_index,
    };
    vec![
        row(
            "call_resolutions",
            |ctx| &mut ctx.in_progress.call_resolutions,
            Some((owner, 1)),
            None,
        ),
        row(
            "call_candidates",
            |ctx| &mut ctx.in_progress.call_candidates,
            vec![member(1), member(2)],
            vec![member(3)],
        ),
        row(
            "refused_call_candidates",
            |ctx| &mut ctx.in_progress.refused_call_candidates,
            vec![member(4)],
            vec![member(5), member(6)],
        ),
        set("reported_calls", |ctx| &mut ctx.in_progress.reported_calls),
        row(
            "path_resolutions",
            |ctx| &mut ctx.in_progress.path_resolutions,
            member(7),
            ResolvedName::Type(owner),
        ),
        row(
            "field_resolutions",
            |ctx| &mut ctx.in_progress.field_resolutions,
            Some((owner, 8)),
            Some((owner, 9)),
        ),
        row(
            "method_ref_resolutions",
            |ctx| &mut ctx.in_progress.method_ref_resolutions,
            None,
            Some((owner, 10)),
        ),
        row(
            "constructor_resolutions",
            |ctx| &mut ctx.in_progress.constructor_resolutions,
            (owner, 11),
            (owner, 12),
        ),
        row(
            "delegated_constructors",
            |ctx| &mut ctx.in_progress.delegated_constructors,
            (owner, 13),
            (owner, 14),
        ),
        row_shown(
            "invocations",
            |ctx| &mut ctx.in_progress.invocations,
            Invocation {
                polymorphic_signature: false,
                member: (owner, 19),
                vararg_element: None,
                method_type_params: None,
                signature_parameters: None,
                signature_result: Some(int),
                unchecked_args: Vec::new(),
                unchecked_bound: false,
            },
            Invocation {
                polymorphic_signature: true,
                member: (owner, 20),
                vararg_element: Some(long),
                method_type_params: Some(owner),
                signature_parameters: Some(Box::new([long])),
                signature_result: Some(long),
                unchecked_args: vec![(argument, int)],
                unchecked_bound: true,
            },
            |v| {
                format!(
                    "{:?}",
                    (
                        v.polymorphic_signature,
                        v.member,
                        v.vararg_element,
                        v.method_type_params,
                        &v.signature_parameters,
                        v.signature_result,
                        &v.unchecked_args,
                        v.unchecked_bound
                    )
                )
            },
        ),
        row(
            "raw_method_ref_qualifiers",
            |ctx| &mut ctx.in_progress.raw_method_ref_qualifiers,
            false,
            true,
        ),
        row(
            "method_type_args",
            |ctx| &mut ctx.in_progress.method_type_args,
            (owner, vec![int]),
            (owner, vec![long, int]),
        ),
        set("self_recursive_calls", |ctx| {
            &mut ctx.in_progress.self_recursive_calls
        }),
        row(
            "operator_resolutions",
            |ctx| &mut ctx.operator_resolutions,
            (owner, 15),
            (owner, 16),
        ),
        row(
            "invoked_operators",
            |ctx| &mut ctx.invoked_operators,
            (owner, 17),
            (owner, 18),
        ),
        row(
            "value_callees",
            |ctx| &mut ctx.value_callees,
            (ctx.func, binding(ctx, "x")),
            (ctx.func, binding(ctx, "keep")),
        ),
        set("java_property_calls", |ctx| &mut ctx.java_property_calls),
    ]
}

fn smart_cast_rows<'db>(ctx: &InferenceContext<'db>) -> Vec<Row<'db>> {
    let Parts { int, long, .. } = parts(ctx);
    let argument = site(ctx).argument;
    let (func, x, scope) = (ctx.func, binding(ctx, "x"), ctx.bwsm.scopes.root);
    let report = |kind, end| UnstableSmartcast {
        declared: int,
        report: Diagnostic::new(kind, TextRange::new(TextSize::new(0), TextSize::new(end))),
    };
    let pending = |declared, narrowed, kind| PendingLocalSmartcast {
        read_expr: argument,
        owner: func,
        binding: x,
        read: LocalRead {
            body: func,
            expr: argument,
            scope,
            at: TextSize::new(3),
            narrowed: Some(narrowed),
        },
        kind,
        declared,
        narrowed,
        recorded_smart_cast: true,
        suppress_diagnostic: false,
    };
    let member = report(DiagnosticKind::KTypeMismatch, 1);
    let captured = pending(
        int,
        long,
        DiagnosticKind::KCapturedVariableSmartcastImpossible,
    );
    vec![
        row(
            "unstable_smartcasts",
            |ctx| &mut ctx.in_progress.unstable_smartcasts,
            member.clone(),
            report(DiagnosticKind::KTypeMismatch, 2),
        ),
        row(
            "unstable_type_tests",
            |ctx| &mut ctx.in_progress.unstable_type_tests,
            UnstableTypeTest {
                narrowed: long,
                demands: [
                    SmartcastDemand::Member(member.clone()),
                    SmartcastDemand::Local(captured.clone()),
                ]
                .into_iter()
                .collect(),
            },
            UnstableTypeTest {
                narrowed: int,
                demands: std::iter::once(SmartcastDemand::Member(member)).collect(),
            },
        ),
        row(
            "pending_local_smartcasts",
            |ctx| &mut ctx.in_progress.pending_local_smartcasts,
            captured,
            pending(long, int, DiagnosticKind::KTypeMismatch),
        ),
        set("smart_casts", |ctx| &mut ctx.smart_casts),
        set("smart_cast_reads", |ctx| &mut ctx.smart_cast_reads),
        row(
            "smart_cast_declared_types",
            |ctx| &mut ctx.smart_cast_declared_types,
            (int, long),
            (long, int),
        ),
        row_shown(
            "call_contract_narrowings",
            |ctx| &mut ctx.call_contract_narrowings,
            CallContractNarrowings {
                on_true: vec![(NarrowTarget::Local(x), Narrowing::NotNull)],
                on_false: vec![(NarrowTarget::Local(x), Narrowing::Null)],
                on_null: vec![(NarrowTarget::Local(x), Narrowing::IsType(int))],
                on_not_null: vec![(NarrowTarget::Local(x), Narrowing::IsType(long))],
            },
            CallContractNarrowings::default(),
            |c| {
                format!(
                    "{:?}",
                    (&c.on_true, &c.on_false, &c.on_null, &c.on_not_null)
                )
            },
        ),
    ]
}

fn call_rows<'db>(ctx: &InferenceContext<'db>) -> Vec<Row<'db>> {
    let Parts { owner, int, long } = parts(ctx);
    let argument = site(ctx).argument;
    let invocation = |index, result: Option<Type<'db>>| KotlinInvocationFact {
        member: (owner, index),
        is_constructor: result.is_some(),
        vararg_element: result,
        signature_parameters: result.map(|ty| vec![ty].into_boxed_slice()),
        signature_result: result,
        extension_receiver: result,
        suspend: result.is_none(),
        awaits_completion: result.is_some(),
    };
    let sources = |name| SchemaSources {
        schema: TypeId::new(
            ctx.db,
            DeclOrigin::Source(ctx.file),
            FqName::new(SmolStr::default(), Box::new([SmolStr::new_static(name)])),
        ),
        columns: Box::new([]),
    };
    vec![
        row(
            "schema_sources",
            |ctx| &mut ctx.in_progress.schema_sources,
            sources("Earlier"),
            sources("Attempt"),
        ),
        row(
            "call_arg_targets",
            |ctx| &mut ctx.call_arg_targets,
            vec![(argument, int)],
            vec![(argument, long)],
        ),
        set("targeted_calls", |ctx| &mut ctx.targeted_calls),
        set("open_calls", |ctx| &mut ctx.open_calls),
        row_shown(
            "kotlin_invocations",
            |ctx| &mut ctx.kotlin_invocations,
            invocation(1, Some(int)),
            invocation(2, None),
            |fact| {
                let KotlinInvocationFact {
                    member,
                    is_constructor,
                    vararg_element,
                    signature_parameters,
                    signature_result,
                    extension_receiver,
                    suspend,
                    awaits_completion,
                } = fact;
                let types = (vararg_element, signature_parameters, signature_result);
                let flags = (is_constructor, suspend, awaits_completion);
                format!("{:?}", (member, types, extension_receiver, flags))
            },
        ),
        row(
            "kotlin_reference_sites",
            |ctx| &mut ctx.kotlin_reference_sites,
            (Some(int), false, SmolStr::new_static("f")),
            (None, true, SmolStr::new_static("g")),
        ),
        row(
            "kotlin_callable_refs",
            |ctx| &mut ctx.kotlin_callable_refs,
            CallableRefMeta {
                property_mutable: Some(false),
                adapted: true,
                accepts_nullable_receiver: true,
            },
            CallableRefMeta {
                property_mutable: None,
                adapted: false,
                accepts_nullable_receiver: false,
            },
        ),
    ]
}

fn closure_rows<'db>() -> Vec<Row<'db>> {
    vec![
        set("in_place_closures", |ctx| &mut ctx.in_place_closures),
        set("unclassified_closures", |ctx| {
            &mut ctx.unclassified_closures
        }),
        row(
            "in_place_lambdas",
            |ctx| &mut ctx.in_place_lambdas,
            InvocationKind::ExactlyOnce,
            InvocationKind::AtLeastOnce,
        ),
        set("inline_loop_lambdas", |ctx| &mut ctx.inline_loop_lambdas),
        set("postponed_consumed_args", |ctx| {
            &mut ctx.postponed_consumed_args
        }),
    ]
}

fn postponed_rows<'db>(ctx: &InferenceContext<'db>) -> Vec<Row<'db>> {
    let Parts { owner, int, long } = parts(ctx);
    let argument = site(ctx).argument;
    let nested = |ret| NestedCall {
        call: argument,
        owner,
        declared_bounds: vec![vec![ret]],
        pairs: vec![(ret, int)],
        joined: Vec::new(),
        ret,
        throws: vec![0],
        exact: vec![(0, ret)],
        recorded: Vec::new(),
        pending: vec![(0, argument)],
    };
    // Two flow points of a walk of the same body.
    let mut walk = InferenceContext::new(
        ctx.db,
        ctx.func,
        Arc::clone(&ctx.bwsm),
        Arc::clone(&ctx.file_import_map),
    );
    let (entry, later) = (walk.refinements.freeze_point(), walk.refinements.top());
    vec![
        row(
            "nested_calls",
            |ctx| &mut ctx.nested_calls,
            nested(int),
            nested(long),
        ),
        row(
            "kotlin_nested_no_information",
            |ctx| &mut ctx.kotlin_nested_no_information,
            vec![(0, SmolStr::new_static("T"))],
            vec![(1, SmolStr::new_static("U"))],
        ),
        row(
            "kotlin_suspended",
            |ctx| &mut ctx.kotlin_suspended,
            entry,
            later,
        ),
        row(
            "kotlin_joined_lambda_results",
            |ctx| &mut ctx.kotlin_joined_lambda_results,
            vec![Some(argument)],
            vec![None],
        ),
        set("postponed_branch_results", |ctx| {
            &mut ctx.postponed_branch_results
        }),
        set("inferred_invocations", |ctx| &mut ctx.inferred_invocations),
    ]
}
