// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin diagnostic checks for Java type annotations, nullability, and
//! read-only collection mutability.

#[cfg(test)]
use vlie_test_support as _;

use smol_str::SmolStr;
use vlie_core::KotlincChange;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind, WarningEnhancementOrigin};

use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::Candidate;
use vlie_type_relations::SubtypeChecker;

mod lambda_returns;

pub use lambda_returns::collect_lambda_returned_exprs;
use vlie_type_nullability_java::fqn_dotted;

/// Resolved call, property, or operator target for post-selection receiver
/// warning checks (`K12014`–`K12016`).
pub struct SelectedReceiverTarget<'a, 'db> {
    pub resolved: &'a ResolvedName<'db>,
    pub member_name: &'a str,
    pub arity: usize,
    pub is_property: bool,
}

/// Check a Kotlin value-to-expected-type boundary (`actual` flowing into
/// `expected`) for a warning-mode Java annotation mismatch (`K12013` /
/// `K12016`).
///
/// Only fires when the flexible base types ARE assignable (so hard errors are
/// never duplicated) and the warning-enhanced types are NOT assignable.
/// Attributes `K12013` vs `K12016` by checking whether applying Java-annotation
/// enhancements alone already produces the mismatch.
pub fn check_enhanced_type_mismatch<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    actual: Type<'db>,
    expected: Type<'db>,
) {
    let db = ctx.db;
    if ctx.file_import_map.language == vlie_core::Language::Java {
        return;
    }
    if !ctx.check_enabled(DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations)
        && !ctx
            .check_enabled(DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava)
    {
        return;
    }
    if !actual.has_enhanced_for_warning(db) && !expected.has_enhanced_for_warning(db) {
        return;
    }
    if actual.has_error(db) || expected.has_error(db) {
        return;
    }
    let enhanced_actual = actual.enhanced_for_warning(db);
    let enhanced_expected = expected.enhanced_for_warning(db);
    if enhanced_actual == actual && enhanced_expected == expected {
        return;
    }
    let mut checker = SubtypeChecker::new(db, ctx.view).with_sam_rule(ctx.sam_rule());
    // Never emit a warning if the unenhanced base types already fail.
    if !checker.is_assignable(actual, expected) {
        return;
    }
    if checker.is_assignable(enhanced_actual, enhanced_expected) {
        return;
    }
    let range = ctx.expr_diagnostic_range(expr);
    if range.is_empty() {
        return;
    }
    // Attribute the mismatch to the enhancement origin that actually causes it:
    // if Java-annotation enhancements alone break assignability, report K12013;
    // otherwise the mismatch only arises from an explicit nullable type argument
    // and reports K12016.
    let java_actual =
        actual.enhanced_for_warning_with_origin(db, WarningEnhancementOrigin::JavaAnnotation);
    let java_expected =
        expected.enhanced_for_warning_with_origin(db, WarningEnhancementOrigin::JavaAnnotation);
    let caused_by_java_ann = !checker.is_assignable(java_actual, java_expected);
    let (kind, report_actual, report_expected) = if caused_by_java_ann {
        (
            DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations,
            java_actual,
            java_expected,
        )
    } else {
        (
            DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava,
            enhanced_actual,
            enhanced_expected,
        )
    };
    if !ctx.check_enabled(kind) {
        return;
    }
    vlie_runtime::counters::record_check(kind);
    let printer = ctx.type_printer();
    let actual_str = printer.display_type(report_actual);
    let expected_str = printer.display_type(report_expected);
    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
        kind,
        range,
        [SmolStr::new(&actual_str), SmolStr::new(&expected_str)],
    ));
}

/// Check a Kotlin member call, property access, or operator receiver AFTER
/// target resolution has succeeded for warning-mode nullability (`K12014` /
/// `K12016`) and collection mutability (`K12015`) mismatches.
pub fn check_enhanced_dispatch_receiver<'db>(
    ctx: &mut InferenceContext<'db>,
    access_expr: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    recv_ty: &InferTy<'db>,
    target: &SelectedReceiverTarget<'_, 'db>,
) {
    let db = ctx.db;
    if ctx.file_import_map.language == vlie_core::Language::Java
        || matches!(target.resolved, ResolvedName::Error)
    {
        return;
    }
    if !ctx.check_enabled(DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations)
        && !ctx
            .check_enabled(DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava)
        && !ctx.check_enabled(DiagnosticKind::KReceiverMutabilityMismatchBasedOnJavaAnnotations)
        && !ctx.check_enabled(DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations)
    {
        return;
    }
    let InferTy::Resolved(actual) = ctx.table.shallow_resolve(recv_ty.clone()) else {
        return;
    };
    if !actual.has_enhanced_for_warning(db) || actual.has_error(db) {
        return;
    }
    let enhanced = actual.enhanced_for_warning(db);
    let range = ctx.expr_diagnostic_range(receiver_expr);
    if range.is_empty() {
        return;
    }

    // 1. Receiver nullability mismatch (`K12014` or `K12016`).
    // Safe calls (`?.`) handle receiver nullability, so only skip nullability
    // checks for safe calls (mutability is still checked below).
    if !ctx.safe_call_inner.contains_key(&access_expr)
        && actual.nullability(db) != Nullability::Nullable
        && enhanced.nullability(db) == Nullability::Nullable
        && !selected_target_accepts_nullable_receiver(ctx, access_expr, enhanced, target)
    {
        let top_is_explicit = actual
            .warning_enhancement(db)
            .is_some_and(|ew| ew.origin == WarningEnhancementOrigin::ExplicitTypeArgument);
        let kind = if top_is_explicit {
            DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava
        } else {
            DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations
        };
        if ctx.check_enabled(kind) {
            vlie_runtime::counters::record_check(kind);
            let printer = ctx.type_printer();
            let enhanced_str = printer.display_type(enhanced);
            if top_is_explicit {
                let non_null = printer.display_type(
                    vlie_type_hierarchy::kotlin_nullability::non_null(db, ctx.view, enhanced),
                );
                ctx.in_progress.diagnostics.push(Diagnostic::with_args(
                    kind,
                    range,
                    [SmolStr::new(&enhanced_str), SmolStr::new(&non_null)],
                ));
            } else {
                ctx.in_progress.diagnostics.push(Diagnostic::with_args(
                    kind,
                    range,
                    [SmolStr::new(&enhanced_str)],
                ));
            }
        }
    }

    // 2. Receiver mutability mismatch (`K12015` for dispatch members,
    // `K12013` when an extension such as `MutableCollection.plusAssign`
    // requires a mutable extension receiver) — runs for both `.` and `?.`.
    if let (
        TypeKind::Applied {
            base: actual_base, ..
        },
        TypeKind::Applied {
            base: enhanced_base,
            ..
        },
    ) = (actual.kind(db), enhanced.kind(db))
        && actual_base != enhanced_base
        && is_read_only_collection_of_mutable(db, *enhanced_base, *actual_base)
    {
        let target_ext =
            vlie_inference_overload_applicability::receiver_reachability::Reached::on_value(
                ctx,
                access_expr,
                target.resolved,
                enhanced,
            );
        if let Some(ext) = Candidate::extension_function(ctx, &target_ext, target_ext.site(ctx)) {
            if let Some(&ext_recv) = ext.params.first()
                && let TypeKind::Applied { base: ext_base, .. } = ext_recv.kind(db)
                && is_mutable_kotlin_collection(db, *ext_base)
            {
                let has_read_only_overload = vlie_inference_references_kotlin::qualified_call_candidates::extensions_in_scope(
                    ctx,
                    access_expr,
                    target.member_name,
                    enhanced,
                )
                .iter()
                .any(|ext_name| {
                    Candidate::extension_function(ctx, ext_name, ext_name.site(ctx)).is_some_and(
                        |cand| {
                            cand.takes_arity(target.arity + 1)
                                && cand.params.first().is_some_and(|&r| {
                                    !matches!(
                                        r.kind(db),
                                        TypeKind::Applied { base, .. }
                                            if is_mutable_kotlin_collection(db, *base)
                                    )
                                })
                        },
                    )
                });
                if !has_read_only_overload
                    && ctx.check_enabled(DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations)
                {
                    vlie_runtime::counters::record_check(
                        DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations,
                    );
                    let printer = ctx.type_printer();
                    let enhanced_str = printer.display_type(enhanced);
                    let expected_str = printer.display_type(ext_recv);
                    ctx.in_progress.diagnostics.push(Diagnostic::with_args(
                        DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations,
                        range,
                        [SmolStr::new(&enhanced_str), SmolStr::new(&expected_str)],
                    ));
                }
            }
        } else if !selected_target_available_on_read_only(ctx, enhanced, *enhanced_base, target)
            && ctx.check_enabled(DiagnosticKind::KReceiverMutabilityMismatchBasedOnJavaAnnotations)
        {
            vlie_runtime::counters::record_check(
                DiagnosticKind::KReceiverMutabilityMismatchBasedOnJavaAnnotations,
            );
            let printer = ctx.type_printer();
            let enhanced_str = printer.display_type(enhanced);
            let mutable_name = mutable_collection_display_name(db, *actual_base);
            ctx.in_progress.diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::KReceiverMutabilityMismatchBasedOnJavaAnnotations,
                range,
                [SmolStr::new(&enhanced_str), SmolStr::new(mutable_name)],
            ));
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
    let db = ctx.db;
    if ctx.file_import_map.language == vlie_core::Language::Java {
        return;
    }
    if !ctx.check_enabled(DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations)
        && !ctx
            .check_enabled(DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava)
    {
        return;
    }
    let InferTy::Resolved(actual) = ctx.table.shallow_resolve(recv_ty.clone()) else {
        return;
    };
    if !actual.has_enhanced_for_warning(db) || actual.has_error(db) {
        return;
    }
    let enhanced = actual.enhanced_for_warning(db);
    if actual.nullability(db) == Nullability::Nullable
        || enhanced.nullability(db) != Nullability::Nullable
    {
        return;
    }
    let range = ctx.expr_diagnostic_range(receiver_expr);
    if range.is_empty() {
        return;
    }
    let top_is_explicit = actual
        .warning_enhancement(db)
        .is_some_and(|ew| ew.origin == WarningEnhancementOrigin::ExplicitTypeArgument);
    let kind = if top_is_explicit {
        DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava
    } else {
        DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations
    };
    if !ctx.check_enabled(kind) {
        return;
    }
    vlie_runtime::counters::record_check(kind);
    let printer = ctx.type_printer();
    let enhanced_str = printer.display_type(enhanced);
    if top_is_explicit {
        let non_null = printer.display_type(vlie_type_hierarchy::kotlin_nullability::non_null(
            db, ctx.view, enhanced,
        ));
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            kind,
            range,
            [SmolStr::new(&enhanced_str), SmolStr::new(&non_null)],
        ));
    } else {
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            kind,
            range,
            [SmolStr::new(&enhanced_str)],
        ));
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
    if ctx.file_import_map.language == vlie_core::Language::Java {
        return;
    }
    let last_vararg_elem = varargs
        .then(|| {
            params.last().map(|&last| {
                vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, last).unwrap_or(last)
            })
        })
        .flatten();
    let fixed_len = if varargs {
        params.len().saturating_sub(1)
    } else {
        params.len()
    };
    for (i, (&arg_expr, arg_ty)) in args.iter().zip(arg_tys.iter()).enumerate() {
        let expected = if i < fixed_len {
            params[i]
        } else if let Some(elem) = last_vararg_elem {
            elem
        } else {
            continue;
        };
        if matches!(ctx.bwsm.body.exprs[arg_expr], Expr::Lambda { .. }) {
            let expected_ret = match expected.kind(ctx.db) {
                TypeKind::Function { ret, .. } => Some(*ret),
                _ => vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(
                    expected, ctx,
                )
                .map(|(_, ret)| ret),
            };
            if let Some(ret) = expected_ret {
                let replace = ctx
                    .lambda_targets
                    .get(&arg_expr)
                    .is_none_or(|prev| prev.has_infer_var(ctx.db) && !ret.has_infer_var(ctx.db));
                if replace {
                    ctx.lambda_targets.insert(arg_expr, ret);
                }
            }
            continue;
        }
        let InferTy::Resolved(actual) = ctx.table.shallow_resolve(arg_ty.clone()) else {
            continue;
        };
        check_enhanced_type_mismatch(ctx, arg_expr, actual, expected);
    }
}

/// Check every Kotlin lambda's returned expressions against its expected return
/// type for warning-mode Java annotation mismatches (`K12013` / `K12016`).
pub fn check_kotlin_lambda_returns<'db>(ctx: &mut InferenceContext<'db>) {
    let db = ctx.db;
    if ctx.file_import_map.language == vlie_core::Language::Java
        || ctx.lambda_targets.is_empty()
        || !ctx.kotlinc_has(KotlincChange::JavaNullabilityOfReturnedValue)
    {
        return;
    }
    let mut targets: Vec<(ExprId<'db>, Type<'db>)> =
        ctx.lambda_targets.iter().map(|(&l, &t)| (l, t)).collect();
    // Deterministic diagnostic order independent of FxHashMap iteration order.
    targets.sort_by_key(|(lambda, _)| lambda.into_raw());
    for (lambda, target) in targets {
        if target.has_error(db)
            || target.has_infer_var(db)
            || vlie_type_views::kotlin_view::is_unit(db, ctx.view, target)
        {
            continue;
        }
        let Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
            continue;
        };
        let mut returned = Vec::new();
        collect_lambda_returned_exprs(ctx, lambda, body, &mut returned);
        for ret_expr in returned {
            let InferTy::Resolved(actual) = ctx.table.shallow_resolve(ctx.expr_ty(ret_expr)) else {
                continue;
            };
            check_enhanced_type_mismatch(ctx, ret_expr, actual, target);
        }
    }
}

// ── Selected receiver target helpers ────────────────────────────────────────

/// Whether the selected target accepts a nullable receiver.
///
/// Only a selected extension function whose own receiver parameter is nullable
/// (such as `fun String?.ext()`) accepts a nullable receiver; a member
/// selected on the flexible base type (including `Any.toString()` when it
/// beats `Any?.toString()` on `String!`) always requires a non-null dispatch
/// receiver, matching `kotlinc`.
fn selected_target_accepts_nullable_receiver<'db>(
    ctx: &InferenceContext<'db>,
    access_expr: ExprId<'db>,
    enhanced: Type<'db>,
    target: &SelectedReceiverTarget<'_, 'db>,
) -> bool {
    let db = ctx.db;
    let target = vlie_inference_overload_applicability::receiver_reachability::Reached::on_value(
        ctx,
        access_expr,
        target.resolved,
        enhanced,
    );
    let Some(ext) = Candidate::extension_function(ctx, &target, target.site(ctx)) else {
        return false;
    };
    ext.params
        .first()
        .is_some_and(|&r| extension_receiver_accepts_nullable(db, ctx.view, r))
}

fn extension_receiver_accepts_nullable<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ext_recv: Type<'db>,
) -> bool {
    ext_recv.nullability(db) == Nullability::Nullable
        || matches!(ext_recv.kind(db), TypeKind::TypeParam { .. })
            && vlie_type_hierarchy::kotlin_nullability::holds_null(db, view, ext_recv)
}

/// Whether the selected call/property/operator target is valid on the read-only
/// Kotlin collection interface `enhanced` (`ro_base`), matching the actual
/// selected signature rather than member name alone.
fn selected_target_available_on_read_only<'db>(
    ctx: &InferenceContext<'db>,
    enhanced: Type<'db>,
    ro_base: TypeId<'db>,
    target: &SelectedReceiverTarget<'_, 'db>,
) -> bool {
    let db = ctx.db;
    if matches!(target.member_name, "toString" | "equals" | "hashCode") && target.arity <= 1 {
        return true;
    }

    // For a member resolved on the Java collection class, check whether the
    // read-only Kotlin interface (or any of its supertypes) declares a member
    // with the same name AND compatible arity (or a shown read-only Java member).
    if !matches!(ro_base.origin(db), DeclOrigin::Error) {
        let mut classes = vec![ro_base];
        for sup in
            vlie_type_hierarchy::supertypes::parameterized_supertypes(db, ctx.view, enhanced).iter()
        {
            if let TypeKind::Applied { base, .. } = sup.kind(db) {
                classes.push(*base);
            }
        }
        let name = vlie_item_tree::Name::new(target.member_name);
        for class in classes {
            let decl = ctx.type_decl(class);
            for m in decl
                .members_named_in(db, vlie_core::Language::Kotlin, &name)
                .iter()
            {
                if target.is_property {
                    if matches!(
                        m.kind,
                        vlie_declaration_types::MemberDeclKind::Property { .. }
                    ) || decl.member_param_type_refs(db, m.member_index).is_empty()
                    {
                        return true;
                    }
                } else {
                    let params = decl.member_param_type_refs(db, m.member_index);
                    if params.len() == target.arity {
                        return true;
                    }
                }
            }
            let fqn = class.fqn_ref(db);
            if let Some(simple) = fqn.class_path.last()
                && vlie_declaration_types::shown_java_members(fqn.package.as_str(), simple.as_str())
                    .contains(&target.member_name)
            {
                return true;
            }
        }
        return false;
    }

    // Classpath-less fallback: known mutating collection members are absent
    // from read-only interfaces.
    !matches!(
        target.member_name,
        "add"
            | "addAll"
            | "addFirst"
            | "addLast"
            | "clear"
            | "remove"
            | "removeAll"
            | "removeAt"
            | "removeFirst"
            | "removeLast"
            | "removeIf"
            | "retainAll"
            | "replaceAll"
            | "set"
            | "sort"
            | "put"
            | "putAll"
            | "putIfAbsent"
            | "compute"
            | "computeIfAbsent"
            | "computeIfPresent"
            | "merge"
            | "replace"
            | "setValue"
            | "plusAssign"
            | "minusAssign"
    )
}

fn is_mutable_kotlin_collection<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    matches!(
        fqn_dotted(db, tid).as_str(),
        "kotlin.collections.MutableIterable"
            | "kotlin.collections.MutableCollection"
            | "kotlin.collections.MutableList"
            | "kotlin.collections.MutableSet"
            | "kotlin.collections.MutableMap"
            | "kotlin.collections.MutableIterator"
            | "kotlin.collections.MutableListIterator"
    )
}

// ── Mutability mapping helpers ──────────────────────────────────────────────

/// Map a Java collection type (`java.util.List<T>`) to its read-only Kotlin
/// interface (`kotlin.collections.List<T>`), keeping type arguments and
/// nullability.
pub fn read_only_collection_type<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    vlie_type_nullability_java::read_only_collection_type(ctx.db, ctx.view, ty)
}

fn is_read_only_collection_of_mutable<'db>(
    db: &'db dyn Db,
    ro: TypeId<'db>,
    mutable_or_java: TypeId<'db>,
) -> bool {
    let ro_fqn = fqn_dotted(db, ro);
    let mut_fqn = fqn_dotted(db, mutable_or_java);
    matches!(
        (ro_fqn.as_str(), mut_fqn.as_str()),
        (
            "kotlin.collections.Iterable",
            "java.lang.Iterable" | "kotlin.collections.MutableIterable"
        ) | (
            "kotlin.collections.Collection",
            "java.util.Collection" | "kotlin.collections.MutableCollection"
        ) | (
            "kotlin.collections.List",
            "java.util.List" | "kotlin.collections.MutableList"
        ) | (
            "kotlin.collections.Set",
            "java.util.Set" | "kotlin.collections.MutableSet"
        ) | (
            "kotlin.collections.Map",
            "java.util.Map" | "kotlin.collections.MutableMap"
        ) | (
            "kotlin.collections.Iterator",
            "java.util.Iterator" | "kotlin.collections.MutableIterator"
        ) | (
            "kotlin.collections.ListIterator",
            "java.util.ListIterator" | "kotlin.collections.MutableListIterator"
        )
    )
}

fn mutable_collection_display_name<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> &'static str {
    match fqn_dotted(db, tid).as_str() {
        "java.lang.Iterable" | "kotlin.collections.MutableIterable" => {
            "kotlin/collections/MutableIterable"
        }
        "java.util.Collection" | "kotlin.collections.MutableCollection" => {
            "kotlin/collections/MutableCollection"
        }
        "java.util.List" | "kotlin.collections.MutableList" => "kotlin/collections/MutableList",
        "java.util.Set" | "kotlin.collections.MutableSet" => "kotlin/collections/MutableSet",
        "java.util.Map" | "kotlin.collections.MutableMap" => "kotlin/collections/MutableMap",
        "java.util.Iterator" | "kotlin.collections.MutableIterator" => {
            "kotlin/collections/MutableIterator"
        }
        "java.util.ListIterator" | "kotlin.collections.MutableListIterator" => {
            "kotlin/collections/MutableListIterator"
        }
        _ => "kotlin/collections/MutableCollection",
    }
}
