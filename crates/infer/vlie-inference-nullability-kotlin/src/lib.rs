// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin diagnostic checks for Java type annotations, nullability, and
//! read-only collection mutability.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A value is reported only where the annotation makes it mismatch, not where its type mismatches by itself. | port contract or isolated crate boundary | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/type_mismatch.rs::types_that_already_mismatch_without_the_enhancement_are_not_reported_again` |
//! | An annotation on an element of a type counts as one on the type itself does. | port contract or isolated crate boundary | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/type_mismatch.rs::an_enhancement_inside_a_type_counts_as_one_at_its_top_does` |
//! | A written type argument is reported as one only when it is the whole type of the value. | port contract or isolated crate boundary | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/type_mismatch.rs::an_explicit_type_argument_is_reported_as_one_only_when_it_is_the_whole_type` |
//! | A safe call takes a receiver an annotation makes nullable. | port contract or isolated crate boundary | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/nullable_receivers.rs::a_safe_call_takes_a_nullable_receiver` |
//! | A written type argument decides whether the type parameter of an extension takes null. | port contract or isolated crate boundary | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/nullable_receivers.rs::a_written_type_argument_decides_whether_a_type_parameter_takes_null` |
//! | The elements of an extension receiver are checked against those the extension expects. | port contract or isolated crate boundary | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/extension_receivers.rs::nullable_elements_are_reported_where_an_extension_expects_others` |
//! | An extension that takes a nullable receiver reports mismatching elements as a type mismatch. | port contract or isolated crate boundary | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/extension_receivers.rs::the_outer_nullability_must_mismatch_for_a_nullable_receiver_warning` |
//! | A nested extension receiver mismatch retains the compiler receiver-warning counterpart for suppression. | port contract or isolated crate boundary | REQ-3427 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/extension_receivers.rs::nested_receiver_mismatch_keeps_its_compiler_counterpart` |
//! | A member of a Java collection is reported on a read-only receiver when the read-only Kotlin collection lacks it. | port contract or isolated crate boundary | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/read_only_receivers.rs::members_of_a_list_are_reported_when_the_read_only_list_lacks_them` |
//! | An overload of the standard library that takes the read-only receiver is selected without a report. | port contract or isolated crate boundary | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/read_only_receivers.rs::a_read_only_overload_of_the_standard_library_is_selected_instead` |
//! | A nullable read-only receiver of an extension is reported once. | port contract or isolated crate boundary | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/read_only_receivers.rs::an_extension_refuses_a_nullable_read_only_receiver_once` |
//! | An operand an annotation makes nullable is reported for a built-in operator. | port contract or isolated crate boundary | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/builtin_operators.rs::an_operand_an_annotation_makes_nullable_is_reported` |
//! | A repeated parameter takes each argument from its position on. | port contract or isolated crate boundary | — | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/arguments.rs::a_repeated_parameter_takes_each_argument_from_its_position_on` |
//! | A result type recorded for a lambda is replaced only when it was open. | port contract or isolated crate boundary | — | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/arguments.rs::a_recorded_result_type_is_replaced_only_when_it_was_open` |
//! | A function returns what it declares, whatever its call expects. | port contract or isolated crate boundary | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/lambda_values.rs::a_function_has_to_return_what_it_declares` |
//! | A rule that is off reports nothing and leaves the others on. | configuration, project-model or command-line parsing | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/gates.rs::a_rule_that_is_off_leaves_the_others_on` |
//! | Returned values are checked from the compiler release that checks them. | configuration, project-model or command-line parsing | REQ-9721 | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/conventions/gates.rs::returned_values_are_checked_from_the_release_that_checks_them` |
//! | A return leaves the literal its label names, from any depth. | pure data structure or algorithm | — | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/lambda_returns/nesting.rs::a_label_names_the_literal_a_return_leaves` |
//! | The innermost of two literals with one name is the one a return leaves. | pure data structure or algorithm | — | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/lambda_returns/nesting.rs::the_innermost_of_two_literals_with_one_name_is_left` |
//! | Returned values come in the order of the source. | pure data structure or algorithm | — | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/lambda_returns/returns.rs::the_values_come_in_the_order_of_the_source` |
//! | A function returns its expression body but not the end of its block. | pure data structure or algorithm | — | `tests/crates/vlie-inference-nullability-kotlin-tests/tests/it/lambda_returns/tails.rs::a_function_returns_its_expression_body_but_not_the_end_of_its_block` |

use smol_str::{SmolStr, format_smolstr};
use vlie_core::{KotlincChange, Language};
use vlie_declaration_types::shown_java_members;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::Candidate;
use vlie_inference_context::utils::substitute_type_params;
use vlie_inference_expression_disambiguation::qualified_call_candidates::extensions_in_scope_matching;
use vlie_inference_invocation_checks::invocation_checks::explicit_type_args_at;
use vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope;
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_inference_overload_applicability::delegate_receiver_solving::receiver_solution;
use vlie_inference_overload_applicability::receiver_reachability::Reached;
use vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature;
use vlie_item_tree::Name;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, TypeId};
use vlie_type_hierarchy::kotlin_nullability::{holds_null, non_null};
use vlie_type_hierarchy::supertypes::parameterized_supertypes;
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind, WarningEnhancementOrigin};
use vlie_type_nullability_java::fqn_dotted;
use vlie_type_relations::SubtypeChecker;
use vlie_type_views::kotlin_view;

mod lambda_returns;

pub use lambda_returns::collect_lambda_returned_exprs;
use lambda_returns::returned_exprs;

/// Resolved call, property, or operator target for post-selection receiver
/// warning checks (`K12014`–`K12016`).
pub struct SelectedReceiverTarget<'a, 'db> {
    pub resolved: &'a ResolvedName<'db>,
    pub member_name: &'a str,
    /// How many arguments it takes, none for a property.
    pub arity: usize,
}

/// What a receiver whose null the enhancement adds is reported as.
const NULLABLE_RECEIVER_KINDS: [DiagnosticKind; 2] = [
    DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations,
    DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava,
];

/// Check a Kotlin value-to-expected-type boundary (`actual` flowing into
/// `expected`) for a warning-mode Java annotation mismatch (`K12013` /
/// `K12016`).
///
/// Only fires when the flexible base types ARE assignable (so hard errors are
/// never duplicated) and the warning-enhanced types are NOT assignable. It is
/// `K12016` when one of the two types is itself an explicit nullable type
/// argument, and `K12013` when it only holds one, as `List<String?>` does.
pub fn check_enhanced_type_mismatch<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    actual: Type<'db>,
    expected: Type<'db>,
) {
    let db = ctx.db;
    let kind = type_mismatch_kind(db, actual, expected);
    if !(actual.has_enhanced_for_warning(db) || expected.has_enhanced_for_warning(db))
        || actual.has_error(db)
        || expected.has_error(db)
        || !reports_any(ctx, &[kind])
    {
        return;
    }
    if let Some(enhanced) = enhanced_mismatch(ctx, actual, expected) {
        report_types(ctx, kind, expr, &enhanced);
    }
}

/// `actual` and `expected` with their enhancements applied, when only then a
/// value of the one doesn't fit the other: a mismatch of the types themselves
/// is an error of its own.
fn enhanced_mismatch<'db>(
    ctx: &InferenceContext<'db>,
    actual: Type<'db>,
    expected: Type<'db>,
) -> Option<[Type<'db>; 2]> {
    let enhanced = [actual, expected].map(|ty| ty.enhanced_for_warning(ctx.db));
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view).with_sam_rule(ctx.sam_rule());
    (checker.is_assignable(actual, expected) && !checker.is_assignable(enhanced[0], enhanced[1]))
        .then_some(enhanced)
}

/// Check a Kotlin member call, property access, or operator receiver AFTER
/// target resolution has succeeded for warning-mode nullability (`K12014` /
/// `K12016`) and collection mutability (`K12015`) mismatches.
///
/// An extension takes its receiver as an argument, so it has one mismatch at
/// most: `K12013` unless its receiver gains null that the extension rejects,
/// or `K12016` for an explicit nullable type argument.
pub fn check_enhanced_dispatch_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    access_expr: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    recv_ty: &InferTy<'db>,
    target: &SelectedReceiverTarget<'_, 'db>,
) {
    let [nullable_by_annotation, nullable_by_argument] = NULLABLE_RECEIVER_KINDS;
    if matches!(target.resolved, ResolvedName::Error)
        || !reports_any(
            ctx,
            &[
                nullable_by_annotation,
                nullable_by_argument,
                DiagnosticKind::KReceiverMutabilityMismatchBasedOnJavaAnnotations,
                DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations,
            ],
        )
    {
        return;
    }
    let is_safe = ctx.safe_call_inner.contains_key(&access_expr);
    let Some(receiver) = EnhancedReceiver::of(ctx, receiver_expr, recv_ty, is_safe) else {
        return;
    };
    let reached = Reached::on_value(ctx, access_expr, target.resolved, receiver.enhanced);
    let extension = Candidate::extension_function(ctx, &reached, reached.site(ctx))
        .or_else(|| Candidate::extension_property(ctx, &reached, None));
    if let Some(extension) = extension {
        check_extension_receiver(ctx, access_expr, &receiver, target, &extension);
        return;
    }
    if receiver.gains_null(ctx.db) {
        let expected = non_null(ctx.db, ctx.view, receiver.enhanced);
        receiver.report_nullable(ctx, expected);
    }
    if let Some(mutable_interface) = receiver.mutable_interface(ctx.db)
        && !selected_target_available_on_read_only(ctx, receiver.enhanced, target)
    {
        let enhanced = ctx.type_printer().display_type(receiver.enhanced);
        if let Some(diagnostic) = diagnostic_at(
            ctx,
            DiagnosticKind::KReceiverMutabilityMismatchBasedOnJavaAnnotations,
            receiver_expr,
            [SmolStr::new(&enhanced), mutable_interface],
        ) {
            report(ctx, diagnostic);
        }
    }
}

/// Check a Kotlin built-in numeric/comparison operator receiver (e.g.
/// `@MyNullable Integer + 1`) whose operator resolution bypassed `select` via
/// `operator_call::is_built_in`.
pub fn check_enhanced_builtin_operator_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver_expr: ExprId<'db>,
    recv_ty: &InferTy<'db>,
) {
    if !reports_any(ctx, &NULLABLE_RECEIVER_KINDS) {
        return;
    }
    if let Some(receiver) = EnhancedReceiver::of(ctx, receiver_expr, recv_ty, false)
        && receiver.gains_null(ctx.db)
    {
        let expected = non_null(ctx.db, ctx.view, receiver.enhanced);
        receiver.report_nullable(ctx, expected);
    }
}

/// Check call arguments of a selected Kotlin call against the candidate's
/// substituted parameter types for `K12013` / `K12016`.
///
/// Lambda arguments record their expected return type in `ctx.lambda_targets`
/// (when not already recorded) so [`check_kotlin_lambda_returns`] checks their
/// returned expressions once Phase 2 finishes.
pub fn check_call_arguments_for_warning_mismatch<'db>(
    ctx: &mut InferenceContext<'db>,
    params: &[Type<'db>],
    varargs: bool,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) {
    if ctx.file_import_map.language == Language::Java {
        return;
    }
    let (fixed, repeated) = match params.split_last() {
        Some((&last, fixed)) if varargs => (
            fixed,
            Some(kotlin_view::array_element(ctx.db, ctx.view, last).unwrap_or(last)),
        ),
        _ => (params, None),
    };
    for (index, (&arg, arg_ty)) in args.iter().zip(arg_tys).enumerate() {
        let Some(expected) = fixed.get(index).copied().or(repeated) else {
            break;
        };
        let value = ctx.bwsm.body.unannotated(arg).unwrap_or(arg);
        if matches!(ctx.bwsm.body.exprs[value], Expr::Lambda { .. }) {
            record_lambda_target(ctx, value, expected);
        } else if let InferTy::Resolved(actual) = ctx.table.shallow_resolve(arg_ty.clone()) {
            check_enhanced_type_mismatch(ctx, arg, actual, expected);
        }
    }
}

/// Record what the function or functional interface type `expected` has the
/// literal `lambda` return, unless a target without an open variable is known.
fn record_lambda_target<'db>(
    ctx: &mut InferenceContext<'db>,
    lambda: ExprId<'db>,
    expected: Type<'db>,
) {
    let expected_return = match expected.kind(ctx.db) {
        TypeKind::Function { ret, .. } => Some(*ret),
        _ => extract_sam_signature(expected, ctx).map(|(_, ret)| ret),
    };
    let Some(expected_return) = expected_return else {
        return;
    };
    let replaces = ctx
        .lambda_targets
        .get(&lambda)
        .is_none_or(|known| known.has_infer_var(ctx.db) && !expected_return.has_infer_var(ctx.db));
    if replaces {
        ctx.lambda_targets.insert(lambda, expected_return);
    }
}

/// Check what every Kotlin function literal returns against its result type
/// for warning-mode Java annotation mismatches (`K12013` / `K12016`): a lambda
/// against the one its target expects, a `fun` against the one it declares.
///
/// What an `if`, a `when`, a `try` or an elvis operator gives the literal is
/// not checked: its type is that of the choice, which carries no enhancement.
pub fn check_kotlin_lambda_returns<'db>(ctx: &mut InferenceContext<'db>) {
    let db = ctx.db;
    if ctx.file_import_map.language == Language::Java
        || !ctx.kotlinc_has(KotlincChange::JavaNullabilityOfReturnedValue)
    {
        return;
    }
    let hir = ctx.bwsm.clone();
    for (literal, expr) in hir.body.exprs.iter() {
        let Expr::Lambda {
            return_type, body, ..
        } = expr
        else {
            continue;
        };
        let result = if hir.is_function_expression(literal) {
            return_type.as_ref().map(|written| {
                resolve_type_ref_in_body_scope(ctx, written, ctx.expr_position(literal))
            })
        } else {
            ctx.lambda_targets.get(&literal).copied()
        };
        let Some(result) = result.filter(|&result| {
            !result.has_error(db)
                && !result.has_infer_var(db)
                && !kotlin_view::is_unit(db, ctx.view, result)
        }) else {
            continue;
        };
        for returned in returned_exprs(ctx, literal, *body) {
            if !returned.is_choice
                && let InferTy::Resolved(actual) =
                    ctx.table.shallow_resolve(ctx.expr_ty(returned.expr))
            {
                check_enhanced_type_mismatch(ctx, returned.expr, actual, result);
            }
        }
    }
}

// ── Reports ─────────────────────────────────────────────────────────────────

/// Whether the file under inference is a Kotlin one that has any of `kinds`
/// reported.
fn reports_any(ctx: &InferenceContext<'_>, kinds: &[DiagnosticKind]) -> bool {
    ctx.file_import_map.language != Language::Java
        && kinds.iter().any(|&kind| ctx.check_enabled(kind))
}

/// Make a diagnostic of `kind` at an expression written in the source.
fn diagnostic_at<'db>(
    ctx: &InferenceContext<'db>,
    kind: DiagnosticKind,
    expr: ExprId<'db>,
    args: impl IntoIterator<Item = SmolStr>,
) -> Option<Diagnostic> {
    let range = ctx.expr_diagnostic_range(expr);
    (!range.is_empty() && ctx.check_enabled(kind)).then(|| Diagnostic::with_args(kind, range, args))
}

fn report(ctx: &mut InferenceContext<'_>, diagnostic: Diagnostic) {
    vlie_runtime::counters::record_check(diagnostic.kind);
    ctx.in_progress.diagnostics.push(diagnostic);
}

/// Make a diagnostic of `kind` at `expr` with `types` as its arguments.
fn type_diagnostic<'db>(
    ctx: &InferenceContext<'db>,
    kind: DiagnosticKind,
    expr: ExprId<'db>,
    types: &[Type<'db>],
) -> Option<Diagnostic> {
    let printer = ctx.type_printer();
    let args = types
        .iter()
        .map(|&ty| SmolStr::new(printer.display_type(ty)));
    diagnostic_at(ctx, kind, expr, args)
}

/// Report `kind` at `expr` with `types` as its arguments.
fn report_types<'db>(
    ctx: &mut InferenceContext<'db>,
    kind: DiagnosticKind,
    expr: ExprId<'db>,
    types: &[Type<'db>],
) {
    if let Some(diagnostic) = type_diagnostic(ctx, kind, expr, types) {
        report(ctx, diagnostic);
    }
}

/// Whether `ty` is itself an explicit nullable type argument of a Java call.
fn is_explicit_type_argument<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    (ty.warning_enhancement(db))
        .is_some_and(|enhanced| enhanced.origin == WarningEnhancementOrigin::ExplicitTypeArgument)
}

/// A value-position mismatch belongs to the explicit argument diagnostic
/// only when either whole type is itself such an argument.
fn type_mismatch_kind<'db>(
    db: &'db dyn Db,
    actual: Type<'db>,
    expected: Type<'db>,
) -> DiagnosticKind {
    if is_explicit_type_argument(db, actual) || is_explicit_type_argument(db, expected) {
        DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava
    } else {
        DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations
    }
}

// ── Receivers ───────────────────────────────────────────────────────────────

/// The receiver `expr` of an access, whose type carries an enhancement.
struct EnhancedReceiver<'db> {
    expr: ExprId<'db>,
    actual: Type<'db>,
    /// `actual` with its enhancements applied.
    enhanced: Type<'db>,
}

impl<'db> EnhancedReceiver<'db> {
    /// The receiver `expr` of the type `ty`. That of a safe access is never
    /// null, but may lack a member or have arguments that don't fit.
    fn of(
        ctx: &mut InferenceContext<'db>,
        expr: ExprId<'db>,
        ty: &InferTy<'db>,
        is_safe: bool,
    ) -> Option<Self> {
        let InferTy::Resolved(mut actual) = ctx.table.shallow_resolve(ty.clone()) else {
            return None;
        };
        if is_safe {
            actual = actual.with_top_nullability(ctx.db, Nullability::NotNull);
        }
        (actual.has_enhanced_for_warning(ctx.db) && !actual.has_error(ctx.db)).then(|| Self {
            expr,
            actual,
            enhanced: actual.enhanced_for_warning(ctx.db),
        })
    }

    /// Whether only the enhanced type admits null.
    fn gains_null(&self, db: &'db dyn Db) -> bool {
        self.actual.nullability(db) != Nullability::Nullable
            && self.enhanced.nullability(db) == Nullability::Nullable
    }

    /// The mutable collection interface the receiver has before enhancement,
    /// when the enhanced type is the read-only one.
    fn mutable_interface(&self, db: &'db dyn Db) -> Option<SmolStr> {
        let (TypeKind::Applied { base: actual, .. }, TypeKind::Applied { base: enhanced, .. }) =
            (self.actual.kind(db), self.enhanced.kind(db))
        else {
            return None;
        };
        mutable_counterpart(db, *enhanced, *actual)
    }

    /// Report the null of the enhanced type where `expected` admits none.
    fn report_nullable(&self, ctx: &mut InferenceContext<'db>, expected: Type<'db>) {
        let [by_annotation, by_argument] = NULLABLE_RECEIVER_KINDS;
        if is_explicit_type_argument(ctx.db, self.actual) {
            report_types(ctx, by_argument, self.expr, &[self.enhanced, expected]);
        } else {
            report_types(ctx, by_annotation, self.expr, &[self.enhanced]);
        }
    }
}

/// Check `receiver` against the receiver type of the selected `extension`.
fn check_extension_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    access_expr: ExprId<'db>,
    receiver: &EnhancedReceiver<'db>,
    target: &SelectedReceiverTarget<'_, 'db>,
    extension: &Candidate<'db>,
) {
    let Some(formal) = expected_receiver(ctx, access_expr, extension, receiver.actual)
        .filter(|expected| !expected.has_error(ctx.db))
    else {
        return;
    };
    let Some([enhanced, expected]) = enhanced_mismatch(ctx, receiver.actual, formal) else {
        return;
    };
    if has_fitting_collection_overload(ctx, access_expr, target, extension, enhanced) {
        return;
    }
    let db = ctx.db;
    let kind = type_mismatch_kind(db, receiver.actual, formal);
    // Kotlinc gives its receiver warning to an enhanced nullable extension
    // receiver, even when only a type argument mismatches. Safe-call advice
    // applies only when the enhancement adds null and the target rejects it.
    let counterpart = if kind == DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations
        && holds_null(db, ctx.view, enhanced)
    {
        DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations
    } else {
        kind
    };
    let null = Type::null_type(db);
    if counterpart == DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations
        && receiver.gains_null(db)
        && !SubtypeChecker::new(db, ctx.view).is_assignable(null, expected)
    {
        receiver.report_nullable(ctx, expected);
    } else if let Some(diagnostic) =
        type_diagnostic(ctx, kind, receiver.expr, &[enhanced, expected])
    {
        report(ctx, diagnostic.with_counterpart_of(counterpart));
    }
}

/// The type the call at `access_expr` expects of the receiver of `extension`,
/// with the type arguments written there, or else the ones a receiver of type
/// `actual` gives, in the place of its type parameters.
///
/// `None` when the extension is of one of its own type parameters, `T.also()`
/// or `(T & Any).use()`, which the call infers from the receiver it has. Only
/// a type argument written at the call, `also<String>()`, expects a type.
fn expected_receiver<'db>(
    ctx: &InferenceContext<'db>,
    access_expr: ExprId<'db>,
    extension: &Candidate<'db>,
    actual: Type<'db>,
) -> Option<Type<'db>> {
    let declared = *extension.params.first()?;
    let Some(own) = &extension.type_params else {
        return Some(declared);
    };
    let mut arguments = explicit_type_args_at(ctx, access_expr);
    if arguments.is_empty() {
        let variable = match declared.kind(ctx.db) {
            TypeKind::Intersection(parts) => *parts.first()?,
            _ => declared,
        };
        if matches!(variable.kind(ctx.db), TypeKind::TypeParam { owner, .. } if *owner == own.owner)
        {
            return None;
        }
        arguments = receiver_solution(ctx, extension, actual)?;
    }
    Some(substitute_type_params(ctx, own.owner, declared, &arguments))
}

/// The package whose extensions come in a mutable and a read-only overload.
const COLLECTIONS_PACKAGE: &str = "kotlin.collections";

/// Whether the selected extension is one of `kotlin.collections` and it or an
/// overload there takes the class and the null of the enhanced receiver, as
/// `List<T>.asReversed()` does where `MutableList<T>.asReversed()` is
/// selected: the call selects that one once the annotation is enforced.
fn has_fitting_collection_overload<'db>(
    ctx: &InferenceContext<'db>,
    access_expr: ExprId<'db>,
    target: &SelectedReceiverTarget<'_, 'db>,
    extension: &Candidate<'db>,
    enhanced: Type<'db>,
) -> bool {
    let takes_class = |candidate: &Candidate<'db>| {
        candidate.params.first().is_some_and(|&formal| {
            SubtypeChecker::new(ctx.db, ctx.view)
                .is_assignable(enhanced, with_stars(ctx.db, formal))
        })
    };
    is_declared_in_collections(ctx, target.resolved)
        && (takes_class(extension)
            || extensions_in_scope_matching(
                ctx,
                access_expr,
                target.member_name,
                enhanced,
                &|overload| is_declared_in_collections(ctx, overload),
            )
            .iter()
            .filter_map(|overload| Candidate::extension_function(ctx, overload, overload.site(ctx)))
            .any(|overload| takes_class(&overload)))
}

/// The class type `ty` with a star projection for each of its arguments.
fn with_stars<'db>(db: &'db dyn Db, ty: Type<'db>) -> Type<'db> {
    let TypeKind::Applied { base, args, outer } = ty.kind(db) else {
        return ty;
    };
    let kind = TypeKind::Applied {
        base: *base,
        args: args.iter().map(|_| TypeArg::Star).collect(),
        outer: *outer,
    };
    Type::new(db, kind, ty.nullability(db))
}

fn is_declared_in_collections<'db>(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> bool {
    match *name {
        ResolvedName::Member { owner, .. } => {
            owner.fqn_ref(ctx.db).package.as_str() == COLLECTIONS_PACKAGE
        }
        ResolvedName::TopLevelFn { file, .. } => ctx
            .db
            .lookup_file(file)
            .and_then(|file| ctx.declarations(file).package.as_ref())
            .is_some_and(|package| {
                let segments = package.segments().iter().map(Name::as_str);
                segments.eq(COLLECTIONS_PACKAGE.split('.'))
            }),
        _ => false,
    }
}

// ── Read-only collections ───────────────────────────────────────────────────

/// Whether the selected member is one the read-only Kotlin collection interface
/// `enhanced` has too, matching its name and arity.
fn selected_target_available_on_read_only<'db>(
    ctx: &InferenceContext<'db>,
    enhanced: Type<'db>,
    target: &SelectedReceiverTarget<'_, 'db>,
) -> bool {
    let db = ctx.db;
    if matches!(target.member_name, "toString" | "equals" | "hashCode") && target.arity <= 1 {
        return true;
    }
    // The interface or one of its supertypes declares such a member, or shows
    // the one of the Java class it maps to.
    let name = Name::new(target.member_name);
    let supertypes = parameterized_supertypes(db, ctx.view, enhanced);
    std::iter::once(enhanced)
        .chain(supertypes.iter().copied())
        .filter_map(|ty| match ty.kind(db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        })
        .any(|class| {
            let decl = ctx.type_decl(class);
            let fqn = class.fqn_ref(db);
            let shown = fqn.class_path.last().map_or(&[][..], |simple| {
                shown_java_members(fqn.package.as_str(), simple.as_str())
            });
            shown.contains(&target.member_name)
                || decl
                    .members_named_in(db, Language::Kotlin, &name)
                    .iter()
                    .any(|member| {
                        // A property has no count.
                        let count = decl.member_param_count(db, member.member_index);
                        count.unwrap_or_default() == target.arity
                    })
        })
}

/// The read-only collection interfaces of Kotlin, each with the Java one it
/// maps to. `Mutable` and its name is its mutable interface.
const COLLECTIONS: [(&str, &str); 7] = [
    ("Iterable", "java.lang.Iterable"),
    ("Collection", "java.util.Collection"),
    ("List", "java.util.List"),
    ("Set", "java.util.Set"),
    ("Map", "java.util.Map"),
    ("Iterator", "java.util.Iterator"),
    ("ListIterator", "java.util.ListIterator"),
];

/// The mutable Kotlin interface of the read-only `read_only`, when `mutable`
/// is that interface or the Java one they both map to.
fn mutable_counterpart<'db>(
    db: &'db dyn Db,
    read_only: TypeId<'db>,
    mutable: TypeId<'db>,
) -> Option<SmolStr> {
    let read_only = fqn_dotted(db, read_only);
    let simple = read_only.strip_prefix("kotlin.collections.")?;
    let (_, java) = COLLECTIONS.iter().find(|(name, _)| *name == simple)?;
    let interface = format_smolstr!("kotlin.collections.Mutable{simple}");
    let mutable = fqn_dotted(db, mutable);
    (mutable == *java || mutable == interface).then_some(interface)
}
