// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! javac's off-by-default lint warnings that read a body's types, as one
//! post-pass over the typed body:
//!
//! - `StaticAccessThroughInstance` (J07007): a static field or method reached
//!   through an expression rather than its type (JLS 15.11.1, 15.12.4.1),
//!   javac's `static` category.
//! - `StaticMemberOfUnnamedClassThroughInstance` (J07016): a static method
//!   of an anonymous or local class called through an expression, the same
//!   category.
//! - `StaticInterfaceMethodThroughInstance` (J07017): an interface's static
//!   method called through an expression, an error whatever the lints say
//!   (JLS 15.12.3).
//! - `RedundantCast` (J29002): a cast to the type its operand already has
//!   (JLS 15.16), javac's `cast` category.
//! - `CompoundAssignmentNarrowing` (J08012): a compound assignment whose
//!   right operand's type doesn't convert to the left's by assignment, so the
//!   implicit cast loses precision (JLS 15.26.2), javac's `lossy-conversions`
//!   category.
//! - `UncheckedAssignment` (J09011): a raw value assigned to a parameterized
//!   type, an unchecked conversion (JLS 5.1.9), javac's `unchecked` category.
//! - `UncheckedCast` (J09012): a cast to a parameterized type the run time
//!   can't check, from a raw type or a supertype (JLS 5.5), the same category.
//! - `UncheckedCallOnRawType` (J09013): a method called through a raw
//!   receiver whose parameters name the class's type variables (JLS 4.8),
//!   the same category.
//! - `UncheckedGenericArrayCreation` (J09016): a variable-arity invocation
//!   whose varargs array has a non-reifiable element type (JLS 15.12.4.2),
//!   the same category.
//! - `UncheckedMethodInvocation` (J09017): an invocation applicable only by
//!   an unchecked conversion of an argument (JLS 15.12.2.6), the same
//!   category.
//! - `UncheckedAssignToField` (J09021): an assignment to a field of a raw
//!   type whose type names a type variable of its class (JLS 4.8), the same
//!   category.

use rowan::TextRange;
use rustc_hash::FxHashSet;
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_hir::{Expr, ExprId};
use vlie_resolve::ResolvedName;
use vlie_types::{InferTy, PrimitiveType, TypeKind};

use crate::context::InferenceContext;

pub(crate) fn check_lints(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language != Language::Java {
        return;
    }
    let enabled = |ctx: &InferenceContext<'_>, kind| {
        let on = ctx.check_enabled(kind);
        if on {
            vlie_common::counters::record_check(kind);
        }
        on
    };
    let static_access = enabled(ctx, DiagnosticKind::StaticAccessThroughInstance);
    let cast = enabled(ctx, DiagnosticKind::RedundantCast);
    let lossy = enabled(ctx, DiagnosticKind::CompoundAssignmentNarrowing);
    let unchecked_assign = enabled(ctx, DiagnosticKind::UncheckedAssignment);
    let unchecked_cast = enabled(ctx, DiagnosticKind::UncheckedCast);
    let unchecked_call = enabled(ctx, DiagnosticKind::UncheckedCallOnRawType);
    let generic_array = enabled(ctx, DiagnosticKind::UncheckedGenericArrayCreation);
    let unchecked_invocation = enabled(ctx, DiagnosticKind::UncheckedMethodInvocation);
    let unchecked_field = enabled(ctx, DiagnosticKind::UncheckedAssignToField);
    let raw_type = enabled(ctx, DiagnosticKind::RawTypeUse);
    let mut found = Vec::new();
    if enabled(ctx, DiagnosticKind::RedundantDiamondArguments) {
        redundant_diamond_arguments(ctx, &mut found);
    }
    if enabled(ctx, DiagnosticKind::RedundantLocalType) {
        redundant_local_types(ctx, &mut found);
    }
    if enabled(ctx, DiagnosticKind::RedundantMethodTypeArguments) {
        redundant_method_type_arguments(ctx, &mut found);
    }
    if raw_type {
        raw_method_ref_qualifiers(ctx, &mut found);
        raw_inferred_variable_type_arguments(ctx, &mut found);
    }
    if enabled(ctx, DiagnosticKind::UnsafeVarargsParameterUse) {
        unsafe_varargs_parameter_uses(ctx, &mut found);
    }
    static_interface_method_calls(ctx, &mut found);
    if enabled(
        ctx,
        DiagnosticKind::StaticMemberOfUnnamedClassThroughInstance,
    ) {
        static_members_of_unnamed_classes(ctx, &mut found);
    }
    if !static_access
        && !cast
        && !lossy
        && !unchecked_assign
        && !unchecked_cast
        && !unchecked_call
        && !generic_array
        && !unchecked_invocation
        && !unchecked_field
    {
        ctx.in_progress.diagnostics.extend(found);
        return;
    }
    if generic_array || unchecked_invocation || unchecked_assign {
        invocation_lints(
            ctx,
            generic_array,
            unchecked_invocation,
            unchecked_assign,
            &mut found,
        );
    }
    if unchecked_assign {
        let mut targets: Vec<(ExprId<'_>, vlie_types::Type<'_>)> = ctx
            .in_progress
            .assignment_targets
            .iter()
            .map(|(&value, &to)| (value, to))
            .collect();
        targets.sort_by_key(|&(value, _)| {
            let at = value_site(ctx, value);
            (at.start(), at.end())
        });
        for (value, to) in targets {
            unchecked_assignments(ctx, &mut found, value, to);
        }
    }
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        match expr {
            Expr::Cast {
                expr: operand,
                safe: false,
                ..
            } if unchecked_cast && unchecked_cast_from(ctx, id, *operand) => {
                // javac reports the operand where it reports a value.
                let at = value_site(ctx, *operand);
                if !at.is_empty() {
                    found.push(Diagnostic::new(DiagnosticKind::UncheckedCast, at));
                }
            }
            Expr::Assign { target, .. } if unchecked_field => {
                if let Expr::FieldAccess { receiver, name, .. } = &ctx.bwsm.body.exprs[*target]
                    && let Some(owner) = field_assigned_through_raw(ctx, *target, *receiver)
                    && let Some(at) = ctx.member_selection_range(*target)
                {
                    let owner = owner.fqn(ctx.db).class_path.join(".");
                    found.push(Diagnostic::with_args(
                        DiagnosticKind::UncheckedAssignToField,
                        at,
                        [name.clone(), smol_str::SmolStr::new(owner)],
                    ));
                }
            }
            Expr::Call {
                receiver: Some(r), ..
            } if unchecked_call && call_on_raw_type(ctx, id, *r) => {
                // At the `(` of the argument list, as javac reports a call.
                if let Some(&at) = ctx.bwsm.source_map.invocation_site_in_body(&id) {
                    found.push(Diagnostic::new(DiagnosticKind::UncheckedCallOnRawType, at));
                }
            }
            Expr::Call {
                receiver: None,
                method_name,
                ..
            } if unchecked_call
                && method_name == "super"
                && constructor_of_raw_type(
                    ctx,
                    id,
                    super::resolve::enclosing_class_type_with_identity_args(ctx),
                ) =>
            {
                if let Some(&at) = ctx.bwsm.source_map.invocation_site_in_body(&id) {
                    found.push(Diagnostic::new(DiagnosticKind::UncheckedCallOnRawType, at));
                }
            }
            // A diamond selects a constructor of the parameterized class,
            // whatever erasure an unchecked argument gives its result. An
            // anonymous class's own constructor then invokes one of the
            // supertype that result gives it.
            Expr::New { diamond: false, .. } | Expr::NewAnonymous { .. }
                if unchecked_call
                    && let Some(created) = constructor_site_type(ctx, id)
                    && constructor_of_raw_type(ctx, id, created) =>
            {
                if let Some(at) = creation_site(ctx, id) {
                    found.push(Diagnostic::new(DiagnosticKind::UncheckedCallOnRawType, at));
                }
            }
            _ => {}
        }
        match expr {
            Expr::Call {
                receiver: Some(r), ..
            } if static_access => {
                let member = ctx.in_progress.call_resolutions.get(id).copied().flatten();
                if static_through_instance(ctx, *r, member)
                    && let Some(at) = ctx.member_selection_range(id)
                {
                    found.push(Diagnostic::new(
                        DiagnosticKind::StaticAccessThroughInstance,
                        at,
                    ));
                }
            }
            Expr::FieldAccess { receiver, .. } if static_access => {
                let member = ctx.in_progress.field_resolutions.get(id).copied().flatten();
                if static_through_instance(ctx, *receiver, member)
                    && let Some(at) = ctx.member_selection_range(id)
                {
                    found.push(Diagnostic::new(
                        DiagnosticKind::StaticAccessThroughInstance,
                        at,
                    ));
                }
            }
            Expr::Cast {
                expr: operand,
                safe: false,
                ..
            } if cast && redundant_cast(ctx, id, *operand) => {
                let at = ctx.expr_diagnostic_range(id);
                if !at.is_empty() {
                    found.push(Diagnostic::with_args(
                        DiagnosticKind::RedundantCast,
                        at,
                        [smol_str::SmolStr::new(display(ctx, &ctx.recorded_ty(id)))],
                    ));
                }
            }
            Expr::CompoundAssign { target, value, .. } if lossy => {
                if let (Some(to), Some(from)) = (primitive(ctx, *target), primitive(ctx, *value))
                    && lossy_conversion(ctx, *value, from, to)
                {
                    let at = ctx.expr_diagnostic_range(*value);
                    if !at.is_empty() {
                        found.push(Diagnostic::with_args(
                            DiagnosticKind::CompoundAssignmentNarrowing,
                            at,
                            [
                                smol_str::SmolStr::new(primitive_name(from)),
                                smol_str::SmolStr::new(primitive_name(to)),
                            ],
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    ctx.in_progress.diagnostics.extend(found);
}

/// J09010 at the qualifier of each method reference that searches a raw type
/// (JLS 15.13.1), which names the type raw as a variable's type does; the
/// semantic check reports every other raw type a declaration or expression
/// names, by its syntax.
fn raw_method_ref_qualifiers<'db>(ctx: &InferenceContext<'db>, found: &mut Vec<Diagnostic>) {
    let mut refs: Vec<ExprId<'db>> = ctx
        .in_progress
        .raw_method_ref_qualifiers
        .iter()
        .filter(|&(_, &raw)| raw)
        .map(|(&id, _)| id)
        .collect();
    refs.sort_by_key(|&id| ctx.expr_diagnostic_range(id).start());
    for id in refs {
        let Expr::MethodRef {
            receiver: Some(qualifier),
            ..
        } = &ctx.bwsm.body.exprs[id]
        else {
            continue;
        };
        let InferTy::Resolved(ty) = ctx.expr_ty(*qualifier) else {
            continue;
        };
        let TypeKind::Applied { base, .. } = ty.kind(ctx.db) else {
            continue;
        };
        let fqn = base.fqn(ctx.db);
        let classes = fqn.class_path.join(".");
        let name = if fqn.package.is_empty() {
            classes
        } else {
            format!("{}.{classes}", fqn.package)
        };
        let at = value_site(ctx, *qualifier);
        if !at.is_empty() {
            found.push(Diagnostic::with_args(
                DiagnosticKind::RawTypeUse,
                at,
                [smol_str::SmolStr::new(name)],
            ));
        }
    }
}

/// J09010 at a variable javac types from inference, a bare or `var` lambda
/// parameter or a `var` enhanced `for` variable, for each raw class among
/// its inferred type's arguments. javac attributes a type tree made from
/// the inferred type at the variable's position, and `Check.Validator`
/// leaves the type itself unchecked for rawness, as it does any implicit
/// type, but checks each argument (`visitTypeApply`), and a wildcard's
/// bound (`visitWildcard`), at any depth, except the arguments of an
/// outermost `Class`. An array's element type isn't descended into.
fn raw_inferred_variable_type_arguments<'db>(
    ctx: &mut InferenceContext<'db>,
    found: &mut Vec<Diagnostic>,
) {
    let sites = std::sync::Arc::clone(ctx.sites());
    for &(binding, at) in sites.java().inferred_type_variables_in_body().iter() {
        let Some(ty) = ctx
            .binding_types
            .get(&binding)
            .map(|t| ctx.table.resolve_completely(t.clone(), None, ctx.db))
        else {
            continue;
        };
        let mut raw = Vec::new();
        raw_type_arguments(ctx, ty, true, &mut raw);
        for base in raw {
            let fqn = base.fqn(ctx.db);
            let classes = fqn.class_path.join(".");
            let name = if fqn.package.is_empty() {
                classes
            } else {
                format!("{}.{classes}", fqn.package)
            };
            found.push(Diagnostic::with_args(
                DiagnosticKind::RawTypeUse,
                at,
                [smol_str::SmolStr::new(name)],
            ));
        }
    }
}

/// The raw classes among `ty`'s type arguments, once each, as
/// `Check.Validator.visitTypeApply` finds them: an argument is checked
/// unless `ty` is the outermost type and is `java.lang.Class`, and each
/// argument's own arguments and a wildcard's bound are checked too.
fn raw_type_arguments<'db>(
    ctx: &InferenceContext<'db>,
    ty: vlie_types::Type<'db>,
    outermost: bool,
    out: &mut Vec<vlie_salsa::TypeId<'db>>,
) {
    const MAX_DEPTH: usize = 64;
    let mut visited = FxHashSet::default();
    let mut seen_bases = FxHashSet::default();
    let mut work = vec![(ty, outermost, false, 0usize)];
    while let Some((current, is_outermost, check_raw, depth)) = work.pop() {
        if depth >= MAX_DEPTH {
            continue;
        }
        if check_raw
            && is_raw(ctx, current)
            && let TypeKind::Applied { base, .. } = current.kind(ctx.db)
            && seen_bases.insert(*base)
        {
            out.push(*base);
        }
        if !visited.insert((current, is_outermost)) {
            continue;
        }
        let TypeKind::Applied { base, args, .. } = current.kind(ctx.db) else {
            continue;
        };
        let is_class = base.is(ctx.db, vlie_salsa::WellKnownType::JavaLangClass);
        for arg in args.iter().rev() {
            let (t, checked) = match arg {
                vlie_types::TypeArg::Invariant(t) => (*t, !(is_outermost && is_class)),
                vlie_types::TypeArg::Covariant(t) | vlie_types::TypeArg::Contravariant(t) => {
                    (*t, true)
                }
                _ => continue,
            };
            work.push((t, false, checked, depth + 1));
        }
    }
}

/// J09014 at each use of a `@SafeVarargs` method's or constructor's
/// non-reifiable varargs parameter that converts the array to another type,
/// which can let the array escape with its unchecked element type (JLS
/// 9.6.4.7). javac's `Types.checkUnsafeVarargsConversion` warns, through
/// `Check.ConversionWarner`, when a value whose type is the parameter's own
/// varargs array type is converted to a class type, or to an array type
/// that is no varargs parameter's, and the enclosing method is one
/// `@SafeVarargs` may trust (`Check.isTrustMeAllowedOnMethod`). Only the
/// parameter itself has that type here, so the conversions weighed are the
/// ones it undergoes: a declared local's initializer, an assigned value, a
/// method's returned value, a cast's or an `instanceof`'s operand, an array
/// initializer's element, an invocation's argument, and each result of a
/// conditional or switch expression in one of these. A read of an element,
/// its `length`, a for-each over it, a comparison and a string
/// concatenation convert nothing.
///
/// An argument converts to its formal parameter type as the selected member
/// declares it, with its type arguments substituted. A formal that is a
/// bare type variable is inferred from the argument itself, which then keeps
/// the varargs type, so it is never weighed. A member's own varargs parameter
/// keeps its varargs type unless substitution builds a new one: a class
/// file's never carries it, and a source member's is rebuilt only when it
/// names the member's own type parameters. A lambda's result is left out,
/// because its target is a function type Vlie may still be inferring.
fn unsafe_varargs_parameter_uses<'db>(ctx: &InferenceContext<'db>, found: &mut Vec<Diagnostic>) {
    let Some((binding, name)) = trusted_non_reifiable_varargs(ctx) else {
        return;
    };
    let body = &ctx.bwsm.body;
    let mut sites: Vec<TextRange> = Vec::new();
    let converted = |value: ExprId<'db>, sites: &mut Vec<TextRange>| {
        let mut results = Vec::new();
        conversion_results(body, value, &mut results);
        for result in results {
            if names_binding(ctx, result, binding) {
                let at = value_site(ctx, result);
                if !at.is_empty() {
                    sites.push(at);
                }
            }
        }
    };
    for (_, stmt) in body.stmts.iter() {
        if let vlie_hir::Stmt::Let {
            type_ref: Some(type_ref),
            initializer: Some(init),
            ..
        } = stmt
            && !is_var(type_ref)
        {
            converted(*init, &mut sites);
        }
    }
    let in_lambda = lambda_results(body);
    let value_typed = value_typed_bindings(body);
    for (id, expr) in body.exprs.iter() {
        match expr {
            Expr::Assign { target, value } if !keeps_its_value_type(ctx, *target, &value_typed) => {
                converted(*value, &mut sites);
            }
            Expr::Return {
                value: Some(value), ..
            } if !in_lambda.contains(&id) => converted(*value, &mut sites),
            Expr::Cast { expr: operand, .. } | Expr::TypeCheck { expr: operand, .. } => {
                converted(*operand, &mut sites);
            }
            Expr::ArrayInit { elements, .. } => {
                for &element in elements.iter() {
                    converted(element, &mut sites);
                }
            }
            Expr::Call { args, .. } | Expr::New { args, .. } => {
                let mut results = Vec::new();
                for (index, &arg) in args.iter().enumerate() {
                    results.clear();
                    conversion_results(body, arg, &mut results);
                    if results.iter().any(|&r| names_binding(ctx, r, binding))
                        && argument_converts_varargs(ctx, id, index)
                    {
                        for &result in &results {
                            if names_binding(ctx, result, binding) {
                                let at = value_site(ctx, result);
                                if !at.is_empty() {
                                    sites.push(at);
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    sites.sort_by_key(|at| (at.start(), at.end()));
    sites.dedup();
    found.extend(sites.into_iter().map(|at| {
        Diagnostic::with_args(
            DiagnosticKind::UnsafeVarargsParameterUse,
            at,
            [name.clone()],
        )
    }));
}

/// The binding and name of the body's own varargs parameter when the method
/// or constructor declaring it is validly `@SafeVarargs` (JLS 9.6.4.7: a
/// constructor, or a static, final or, from release 9, private method) and
/// the parameter's element type isn't reifiable (JLS 4.7).
fn trusted_non_reifiable_varargs<'db>(
    ctx: &InferenceContext<'db>,
) -> Option<(vlie_hir::BindingId<'db>, smol_str::SmolStr)> {
    let body = &ctx.bwsm.body;
    let parameter = ctx.java_sites().safe_varargs()?;
    let binding = parameter.binding;
    // The parameter's type, as its first use reads it; an unused parameter
    // converts nothing.
    let (use_site, _) = body
        .exprs
        .iter()
        .find(|&(id, _)| names_binding(ctx, id, binding))?;
    let InferTy::Resolved(ty) = ctx.expr_ty(use_site) else {
        return None;
    };
    let TypeKind::Array(element) = ty.kind(ctx.db) else {
        return None;
    };
    if element.is_reifiable(ctx.db) || has_unknown(ctx, *element) {
        return None;
    }
    let private_allowed = || {
        let versions = vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db));
        vlie_common::JavaFeature::PrivateSafeVarargs.status(versions.java)
            == vlie_common::FeatureStatus::Final
    };
    let trusted = parameter.constructor
        || parameter.is_static
        || parameter.is_final
        || (parameter.is_private && private_allowed());
    trusted.then(|| (binding, body.bindings[binding].name.clone()))
}

/// Whether `expr` is a simple name of the local `binding`.
fn names_binding<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    binding: vlie_hir::BindingId<'db>,
) -> bool {
    match ctx.bwsm.body.exprs[expr] {
        Expr::LocalRef(b) => b == binding,
        Expr::Path(_) => matches!(
            ctx.in_progress.path_resolutions.get(expr),
            Some(ResolvedName::Local(b)) if *b == binding
        ),
        _ => false,
    }
}

/// Whether `type_ref` is `var`, which takes its initializer's type.
fn is_var(type_ref: &vlie_def::TypeRef) -> bool {
    type_ref.is_var()
}

/// Whether an assignment to `target` keeps the value's own type: a local
/// among `value_typed`, which [`value_typed_bindings`] gives.
fn keeps_its_value_type<'db>(
    ctx: &InferenceContext<'db>,
    target: ExprId<'db>,
    value_typed: &FxHashSet<vlie_hir::BindingId<'db>>,
) -> bool {
    let binding = match ctx.bwsm.body.exprs[target] {
        Expr::LocalRef(b) => b,
        Expr::Path(_) => match ctx.in_progress.path_resolutions.get(target) {
            Some(ResolvedName::Local(b)) => *b,
            _ => return false,
        },
        _ => return false,
    };
    value_typed.contains(&binding)
}

/// The locals whose type may be the value assigned to them: those declared
/// `var` or with no type, and the implicitly typed lambda parameters, read in
/// one pass over the body rather than once per assignment.
fn value_typed_bindings<'db>(body: &vlie_hir::Body<'db>) -> FxHashSet<vlie_hir::BindingId<'db>> {
    let bound = |pat: vlie_hir::PatId<'db>| match body.pats[pat] {
        vlie_hir::Pat::Bind { binding, .. } => Some(binding),
        _ => None,
    };
    let declared = body.stmts.iter().filter_map(|(_, s)| match s {
        vlie_hir::Stmt::Let { pat, type_ref, .. } if type_ref.as_ref().is_none_or(is_var) => {
            bound(*pat)
        }
        _ => None,
    });
    let lambda_params = body.exprs.iter().flat_map(|(_, e)| match e {
        Expr::Lambda {
            params,
            param_types,
            ..
        } => params
            .iter()
            .zip(param_types.iter())
            .filter(|(_, t)| t.is_none())
            .filter_map(|(p, _)| bound(*p))
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    });
    declared.chain(lambda_params).collect()
}

/// The expressions whose values `value` converts as a whole (JLS 15.25.3,
/// 15.28.1): each operand of a conditional and each result of a switch
/// expression, through nested ones, or `value` itself.
fn conversion_results<'db>(
    body: &vlie_hir::Body<'db>,
    value: ExprId<'db>,
    out: &mut Vec<ExprId<'db>>,
) {
    let mut work = vec![value];
    while let Some(current) = work.pop() {
        match &body.exprs[current] {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                work.push(*else_branch);
                work.push(*then_branch);
            }
            Expr::Match {
                arms,
                is_expression: true,
                ..
            } => {
                let results = crate::context::switch_results(body, arms);
                work.extend(results.into_iter().rev());
            }
            _ => out.push(current),
        }
    }
}

/// Every expression inside a lambda's body, returns included.
fn lambda_results<'db>(body: &vlie_hir::Body<'db>) -> rustc_hash::FxHashSet<ExprId<'db>> {
    use vlie_hir::HirNode;
    let mut inside = rustc_hash::FxHashSet::default();
    let mut work: Vec<HirNode<'db>> = body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Lambda { body: lambda, .. } => Some(HirNode::Expr(*lambda)),
            _ => None,
        })
        .collect();
    while let Some(node) = work.pop() {
        if let HirNode::Expr(id) = node
            && !inside.insert(id)
        {
            continue;
        }
        vlie_hir::each_child(body, node, |child| work.push(child));
    }
    inside
}

/// Whether argument `index` of the invocation `id` converts to a type other
/// than a varargs parameter's own (see [`unsafe_varargs_parameter_uses`]).
fn argument_converts_varargs<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
    index: usize,
) -> bool {
    let Some((owner, member_index)) = ctx
        .in_progress
        .call_resolutions
        .get(id)
        .copied()
        .flatten()
        .or_else(|| ctx.in_progress.constructor_resolutions.get(&id).copied())
    else {
        return false;
    };
    let Some(declared) = super::candidate::Candidate::of(
        ctx,
        &ResolvedName::Member {
            owner,
            member_index,
        },
        super::candidate::Site::Declared,
    ) else {
        return false;
    };
    let (params, is_vararg) = (declared.params, declared.varargs);
    let Some(last) = params.len().checked_sub(1) else {
        return false;
    };
    let variable_arity = ctx
        .in_progress
        .invocations
        .get(&id)
        .is_some_and(|i| i.member == (owner, member_index) && i.vararg_element.is_some());
    let formal = if variable_arity && index >= last {
        match params[last].kind(ctx.db) {
            TypeKind::Array(element) => *element,
            _ => return false,
        }
    } else {
        match params.get(index) {
            Some(&p) => p,
            None => return false,
        }
    };
    if matches!(
        formal.kind(ctx.db),
        TypeKind::TypeParam { .. } | TypeKind::Error | TypeKind::InferVar { .. }
    ) {
        return false;
    }
    if is_vararg && index == last && !variable_arity {
        // The array passed whole to a varargs parameter. javac reads a member
        // of a class file, the JDK's or another compilation's output, with
        // no varargs type on the parameter.
        if vlie_salsa::javac_reads_class_file(ctx.db, owner, ctx.func.file(ctx.db)) {
            return true;
        }
        let candidate = ResolvedName::Member {
            owner,
            member_index,
        };
        return super::overload::method_type_params(ctx, &candidate)
            .filter(|(_, count)| *count > 0)
            .is_some_and(|(params_owner, _)| formal.mentions_type_param_of(ctx.db, params_owner));
    }
    true
}

/// The lints overload selection decides: J09016 for a variable-arity
/// invocation whose varargs array has a non-reifiable element type (JLS
/// 15.12.4.2) and J09017 for an invocation applicable only by an unchecked
/// conversion (JLS 15.12.2.6), both at the invocation's `(` or `new`, and
/// J09011 at each argument whose conversion to its formal parameter type is
/// unchecked once the method's inferred type arguments are substituted.
fn invocation_lints<'db>(
    ctx: &InferenceContext<'db>,
    generic_array: bool,
    unchecked_invocation: bool,
    unchecked_assign: bool,
    found: &mut Vec<Diagnostic>,
) {
    let db = ctx.db;
    let mut sites: Vec<(TextRange, ExprId<'db>)> = ctx
        .in_progress
        .invocations
        .keys()
        .filter_map(|&id| Some((*ctx.bwsm.source_map.invocation_site_in_body(&id)?, id)))
        .collect();
    sites.sort_by_key(|(at, _)| (at.start(), at.end()));
    for (at, id) in sites {
        let invocation = &ctx.in_progress.invocations[&id];
        let (owner, index) = invocation.member;
        if unchecked_invocation && invocation.is_unchecked() {
            found.push(Diagnostic::with_args(
                DiagnosticKind::UncheckedMethodInvocation,
                at,
                [invoked_name(ctx, id, owner)],
            ));
        }
        if unchecked_assign {
            for &(arg, formal) in &invocation.unchecked_args {
                if let Some(formal) = with_inferred_type_args(ctx, id, invocation, formal)
                    && let InferTy::Resolved(from) = ctx.expr_ty(arg)
                    && super::overload::unchecked_conversion(ctx, from, formal)
                {
                    let at = value_site(ctx, arg);
                    if !at.is_empty() {
                        found.push(Diagnostic::new(DiagnosticKind::UncheckedAssignment, at));
                    }
                }
            }
        }
        if generic_array
            && let Some(element) = vararg_array_element(ctx, id, invocation)
            && !element.is_reifiable(db)
            // An anonymous class's creation invokes the constructor the class
            // declares implicitly, which carries no `@SafeVarargs` (JLS
            // 15.9.5.1).
            && (matches!(ctx.bwsm.body.exprs[id], Expr::NewAnonymous { .. })
                || !trusts_varargs(ctx, owner, index))
        {
            let shown = ctx.type_printer().display_type(element);
            found.push(Diagnostic::with_args(
                DiagnosticKind::UncheckedGenericArrayCreation,
                at,
                [smol_str::SmolStr::new(format!("{shown}[]"))],
            ));
        }
    }
}

/// The element type of the array a variable-arity invocation creates, with
/// the method's inferred type arguments substituted; `None` for a
/// fixed-arity invocation, or one whose element type isn't known.
fn vararg_array_element<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
    invocation: &crate::context::Invocation<'db>,
) -> Option<vlie_types::Type<'db>> {
    with_inferred_type_args(ctx, id, invocation, invocation.vararg_element?)
}

/// `ty`, a type from the signature of the member invocation `id` selected,
/// with the method's inferred type arguments substituted; `None` when one
/// it names isn't known.
fn with_inferred_type_args<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
    invocation: &crate::context::Invocation<'db>,
    mut ty: vlie_types::Type<'db>,
) -> Option<vlie_types::Type<'db>> {
    if let Some(owner) = invocation.method_type_params
        && ty.mentions_type_param_of(ctx.db, owner)
    {
        let (solved_owner, solved) = ctx.in_progress.method_type_args.get(&id)?;
        if *solved_owner != owner {
            return None;
        }
        ty = super::call::substitute_type_params(ctx, owner, ty, solved);
    }
    (!has_unknown(ctx, ty)).then_some(ty)
}

/// Whether `ty` holds a type that isn't known: an error, a class that didn't
/// resolve, or an inference variable left unsolved.
fn has_unknown<'db>(ctx: &InferenceContext<'db>, ty: vlie_types::Type<'db>) -> bool {
    ty.has_error(ctx.db) || ty.has_infer_var(ctx.db)
}

/// Whether `annotation`, written on a member of `owner`, names
/// `java.lang.SafeVarargs`: its name resolves in the scope `owner` is
/// declared in (JLS 6.5.5), where a class of the same package or a
/// single-type import named `SafeVarargs` shadows `java.lang`'s. A name that
/// resolves to no type at all is read as `java.lang`'s when it's written
/// that way or bare, because only the JDK missing from the classpath leaves
/// `java.lang.SafeVarargs` unresolved.
fn is_safe_varargs<'db>(
    ctx: &InferenceContext<'db>,
    owner: vlie_salsa::TypeId<'db>,
    annotation: &vlie_def::Annotation,
) -> bool {
    if annotation.name.as_str() != "SafeVarargs" {
        return false;
    }
    let qualifier = annotation.qualifier.clone().unwrap_or_default();
    let written_java_lang = qualifier.is_empty()
        || (qualifier.len() == 2
            && qualifier[0].as_str() == "java"
            && qualifier[1].as_str() == "lang");
    let type_ref = vlie_def::TypeRef::named(qualifier, annotation.name.clone());
    let resolved = match owner.origin(ctx.db) {
        vlie_salsa::DeclOrigin::Source(_) => {
            vlie_resolve::resolve_type_ref_in_class_in(ctx.db, ctx.view, owner, &type_ref)
        }
        // A local or anonymous class is declared in the body being walked.
        // Its annotations are read where the body declares it (JLS 6.3).
        _ => match super::resolve::resolve_type_ref_in_body_scope(
            ctx,
            &type_ref,
            crate::supertypes::body_declaration_position(ctx.db, owner),
        )
        .kind(ctx.db)
        {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        },
    };
    match resolved {
        Some(tid) => tid
            .fqn(ctx.db)
            .is_annotation(vlie_salsa::WellKnownAnnotation::SafeVarargs),
        None => written_java_lang,
    }
}

/// Whether the method or constructor is validly annotated `@SafeVarargs`
/// (JLS 9.6.4.7): a constructor, a static or final method, or a private
/// method from release 9 on.
fn trusts_varargs<'db>(
    ctx: &InferenceContext<'db>,
    owner: vlie_salsa::TypeId<'db>,
    index: u32,
) -> bool {
    let db = ctx.db;
    let (constructor, modifiers, visibility) = match owner.origin(db) {
        vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. } => {
            let Some(m) = vlie_hir::local_or_anon_member_method(db, owner, index) else {
                return false;
            };
            if !m.annotations.iter().any(|a| is_safe_varargs(ctx, owner, a)) {
                return false;
            }
            (false, m.modifiers, m.visibility)
        }
        // A class file's annotation was checked when it was compiled.
        vlie_salsa::DeclOrigin::Bytecode => {
            return ctx.type_decl(owner).member_safe_varargs(db, index);
        }
        _ => {
            let Some(m) = ctx.type_decl(owner).member(db, index) else {
                return false;
            };
            if !m.annotations.iter().any(|a| is_safe_varargs(ctx, owner, a)) {
                return false;
            }
            (
                matches!(m.kind, vlie_def::MemberDeclKind::Constructor { .. }),
                m.modifiers,
                m.visibility,
            )
        }
    };
    let private_allowed = || {
        let versions = vlie_salsa::resolve_target_versions(db, ctx.func.file(db));
        vlie_common::JavaFeature::PrivateSafeVarargs.status(versions.java)
            == vlie_common::FeatureStatus::Final
    };
    constructor
        || modifiers.contains(vlie_def::Modifiers::STATIC)
        || modifiers.contains(vlie_def::Modifiers::FINAL)
        || (visibility == vlie_def::Visibility::Private && private_allowed())
}

/// The name an invocation's message gives its member: the method's, or the
/// class's for a constructor.
fn invoked_name<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
    owner: vlie_salsa::TypeId<'db>,
) -> smol_str::SmolStr {
    match &ctx.bwsm.body.exprs[id] {
        Expr::Call { method_name, .. }
            if method_name.as_str() != "this" && method_name.as_str() != "super" =>
        {
            method_name.clone()
        }
        _ => owner
            .fqn(ctx.db)
            .class_path
            .last()
            .map(|n| smol_str::SmolStr::new(n.as_str()))
            .unwrap_or_default(),
    }
}

/// J09011 for `value` assigned to `to`, at javac's position for the value.
/// A conditional `?:` or a switch expression in an assignment context is a
/// poly expression whose operands or result expressions each convert to the
/// target (JLS 15.25.3, 15.28.1), so each one that needs the unchecked
/// conversion is reported on its own.
fn unchecked_assignments<'db>(
    ctx: &InferenceContext<'db>,
    out: &mut Vec<Diagnostic>,
    value: ExprId<'db>,
    to: vlie_types::Type<'db>,
) {
    let mut work = vec![value];
    while let Some(current) = work.pop() {
        match &ctx.bwsm.body.exprs[current] {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                work.push(*else_branch);
                work.push(*then_branch);
                continue;
            }
            Expr::Match {
                arms,
                is_expression: true,
                ..
            } => {
                let results = crate::context::switch_results(&ctx.bwsm.body, arms);
                work.extend(results.into_iter().rev());
                continue;
            }
            _ => {}
        }
        // A lambda argument's result expression whose unchecked conversion is
        // accounted for by its enclosing invocation (`J09017`, JLS §15.12.2.6)
        // or by a propagated nested invocation does not emit a separate `J09011`
        // on the lambda body result.
        if let Some(&enclosing_call) = ctx.invocation_lambda_results.get(&current)
            && (ctx
                .in_progress
                .invocations
                .get(&enclosing_call)
                .is_some_and(|i| i.is_unchecked())
                || ctx.propagated_invocations.contains(&enclosing_call))
        {
            continue;
        }
        if let InferTy::Resolved(from) = ctx.expr_ty(current)
            && super::overload::unchecked_conversion(ctx, from, to)
        {
            let at = value_site(ctx, current);
            if !at.is_empty() {
                out.push(Diagnostic::new(DiagnosticKind::UncheckedAssignment, at));
            }
        }
    }
}

/// Where javac reports a diagnostic about `expr`'s value: the `.` of a field
/// access, the `[` of an array access, the `(` of a method call, and the
/// first token of any other expression.
fn value_site<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> TextRange {
    let sites = &ctx.bwsm.source_map;
    if let Some(&at) = sites.selection_site_in_body(&expr) {
        return at;
    }
    if matches!(ctx.bwsm.body.exprs[expr], Expr::Call { .. })
        && let Some(&at) = sites.invocation_site_in_body(&expr)
    {
        return at;
    }
    ctx.expr_diagnostic_range(expr)
}

/// Whether `ty` is a generic class or interface named without type
/// arguments.
fn is_raw<'db>(ctx: &InferenceContext<'db>, ty: vlie_types::Type<'db>) -> bool {
    matches!(
        ty.kind(ctx.db),
        TypeKind::Applied { base, args, .. }
            if args.is_empty() && !vlie_hir::class_type_params(ctx.db, ctx.view,*base).is_empty()
    )
}

/// Whether a cast leaves the target's type arguments unchecked at run time
/// (JLS 5.5).
fn unchecked_cast_from<'db>(
    ctx: &InferenceContext<'db>,
    cast: ExprId<'db>,
    operand: ExprId<'db>,
) -> bool {
    let (InferTy::Resolved(target), InferTy::Resolved(from)) =
        (ctx.recorded_ty(cast), ctx.expr_ty(operand))
    else {
        return false;
    };
    is_unchecked_conversion(ctx, from, target)
}

/// Whether narrowing a `from` to `target` is unchecked (JLS 5.1.6.2): the
/// target's type arguments aren't all unbounded wildcards and nothing about
/// `from` guarantees them, so a run-time test can't confirm them, as the
/// shared casting relation decides it.
pub(super) fn is_unchecked_conversion<'db>(
    ctx: &InferenceContext<'db>,
    from: vlie_types::Type<'db>,
    target: vlie_types::Type<'db>,
) -> bool {
    crate::castability::castability(ctx.db, ctx.view, from, target)
        == crate::castability::Castability::Unchecked
}

/// Whether a call goes through a raw receiver to a method whose declared
/// parameters name a type variable of the class declaring it.
/// J29003 at each class instance creation with explicit type arguments, not
/// a diamond, whose type is its assignment target's own, so the diamond
/// infers the same arguments from the target (JLS 15.9.1), javac's
/// `-XDfind=diamond`.
fn redundant_diamond_arguments<'db>(ctx: &InferenceContext<'db>, found: &mut Vec<Diagnostic>) {
    let mut sites: Vec<TextRange> = Vec::new();
    for (&value, &target) in &ctx.in_progress.assignment_targets {
        let Expr::New {
            type_ref,
            type_args,
            ..
        } = &ctx.bwsm.body.exprs[value]
        else {
            continue;
        };
        let vlie_def::TypeRef::Named {
            type_args: written, ..
        } = type_ref.unannotated()
        else {
            continue;
        };
        if written.is_empty() || !type_args.is_empty() {
            continue;
        }
        let InferTy::Resolved(created) = ctx.expr_ty(value) else {
            continue;
        };
        let TypeKind::Applied { args, .. } = created.kind(ctx.db) else {
            continue;
        };
        let invariant = args
            .iter()
            .all(|a| matches!(a, vlie_types::TypeArg::Invariant(t) if !t.has_error(ctx.db)));
        let strip = |t: vlie_types::Type<'db>| t.with_nullability_stripped(ctx.db);
        if invariant && strip(created) == strip(target) {
            let at = ctx.expr_diagnostic_range(value);
            if !at.is_empty() {
                sites.push(at);
            }
        }
    }
    sites.sort_by_key(|at| (at.start(), at.end()));
    found.extend(
        sites
            .into_iter()
            .map(|at| Diagnostic::new(DiagnosticKind::RedundantDiamondArguments, at)),
    );
}

/// J29004 at each local variable whose declared type is the type of its
/// initializer, so `var` would declare it the same (JLS 14.4.1), javac's
/// `-XDfind=local`. Weighed for an initializer whose type doesn't depend on
/// its target: a literal, a name, a field, an operator's result, a cast or a
/// creation with explicit type arguments.
fn redundant_local_types<'db>(ctx: &InferenceContext<'db>, found: &mut Vec<Diagnostic>) {
    let mut sites: Vec<TextRange> = Vec::new();
    for (_, stmt) in ctx.bwsm.body.stmts.iter() {
        let vlie_hir::Stmt::Let {
            pat,
            type_ref: Some(type_ref),
            initializer: Some(init),
            ..
        } = stmt
        else {
            continue;
        };
        if type_ref.is_var() {
            continue;
        }
        let standalone = match &ctx.bwsm.body.exprs[*init] {
            Expr::Literal(lit) => !matches!(lit.kind, vlie_hir::LiteralKind::Null),
            Expr::LocalRef(_)
            | Expr::Path(_)
            | Expr::FieldAccess { .. }
            | Expr::BinaryOp { .. }
            | Expr::Cast { .. } => true,
            Expr::New { type_ref, .. } => matches!(type_ref.unannotated(),
                vlie_def::TypeRef::Named { type_args, .. } if !type_args.is_empty()),
            _ => false,
        };
        if !standalone || !single_declarator(ctx, *pat) {
            continue;
        }
        let declared =
            super::resolve::resolve_type_ref_in_body_scope(ctx, type_ref, ctx.pat_position(*pat));
        let init_ty = match ctx.expr_ty(*init) {
            InferTy::Resolved(t) => t,
            InferTy::IntLiteral => ctx.value_type(PrimitiveType::Int),
            InferTy::LongLiteral => ctx.value_type(PrimitiveType::Long),
            InferTy::FloatLiteral => ctx.value_type(PrimitiveType::Float),
            InferTy::DoubleLiteral => ctx.value_type(PrimitiveType::Double),
            _ => continue,
        };
        if declared.has_error(ctx.db) || init_ty.has_error(ctx.db) {
            continue;
        }
        let strip = |t: vlie_types::Type<'db>| t.with_nullability_stripped(ctx.db);
        if strip(declared) == strip(init_ty) {
            let at = ctx.pat_range(*pat);
            if !at.is_empty() {
                sites.push(at);
            }
        }
    }
    sites.sort_by_key(|at| (at.start(), at.end()));
    found.extend(
        sites
            .into_iter()
            .map(|at| Diagnostic::new(DiagnosticKind::RedundantLocalType, at)),
    );
}

/// J29006 at each invocation of a generic method with explicit type
/// arguments that inference infers alike (JLS 18.5.1), javac's
/// `-XDfind=method`. Weighed where each type parameter is the whole type of
/// one or more fixed-arity parameters, each given an argument of exactly the
/// explicit type, and no other parameter names a type parameter, so the
/// arguments alone bound each type parameter to its explicit type.
fn redundant_method_type_arguments<'db>(ctx: &InferenceContext<'db>, found: &mut Vec<Diagnostic>) {
    let mut sites: Vec<TextRange> = Vec::new();
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        let Expr::Call {
            args, type_args, ..
        } = expr
        else {
            continue;
        };
        if type_args.is_empty() {
            continue;
        }
        let Some((owner, index)) = ctx.in_progress.call_resolutions.get(id).copied().flatten()
        else {
            continue;
        };
        let candidate = ResolvedName::Member {
            owner,
            member_index: index,
        };
        let Some((params_owner, count)) = super::overload::method_type_params(ctx, &candidate)
        else {
            continue;
        };
        if count != type_args.len() {
            continue;
        }
        let Some(declared) =
            super::candidate::Candidate::of(ctx, &candidate, super::candidate::Site::Declared)
                .filter(|declared| !declared.varargs)
        else {
            continue;
        };
        let params = declared.params;
        if params.len() != args.len() {
            continue;
        }
        let explicit =
            super::overload::explicit_type_arg_types(ctx, type_args, ctx.expr_position(id));
        let strip = |t: vlie_types::Type<'db>| t.with_nullability_stripped(ctx.db);
        let mut bound = vec![false; count];
        let mut redundant = true;
        for (&param, &arg) in params.iter().zip(args.iter()) {
            match param.kind(ctx.db) {
                TypeKind::TypeParam { owner: o, index: i } if *o == params_owner => {
                    let i = usize::from(*i);
                    // A poly argument takes its type from the explicit one.
                    let poly = matches!(
                        ctx.bwsm.body.exprs[arg],
                        Expr::Call { .. }
                            | Expr::New { .. }
                            | Expr::NewAnonymous { .. }
                            | Expr::Lambda { .. }
                            | Expr::MethodRef { .. }
                            | Expr::If { .. }
                            | Expr::Match { .. }
                    );
                    let InferTy::Resolved(arg_ty) = ctx.expr_ty(arg) else {
                        redundant = false;
                        break;
                    };
                    if poly
                        || arg_ty.has_error(ctx.db)
                        || explicit
                            .get(i)
                            .is_none_or(|&e| e.has_error(ctx.db) || strip(e) != strip(arg_ty))
                    {
                        redundant = false;
                        break;
                    }
                    bound[i] = true;
                }
                _ if param.mentions_type_param_of(ctx.db, params_owner) => {
                    redundant = false;
                    break;
                }
                _ => {}
            }
        }
        if redundant
            && bound.iter().all(|&b| b)
            && let Some(&at) = ctx.bwsm.source_map.invocation_site_in_body(&id)
        {
            sites.push(at);
        }
    }
    sites.sort_by_key(|at| (at.start(), at.end()));
    found.extend(
        sites
            .into_iter()
            .map(|at| Diagnostic::new(DiagnosticKind::RedundantMethodTypeArguments, at)),
    );
}

/// Whether the local variable declaration that declares `pat` declares it
/// alone, without array brackets after its name, as `var` requires (JLS
/// 14.4).
fn single_declarator<'db>(ctx: &InferenceContext<'db>, pat: vlie_hir::PatId<'db>) -> bool {
    ctx.java_sites().is_sole_declarator(&pat)
}

/// The class of the field the assignment target `target` names, when it is
/// an instance field reached through the raw receiver `receiver` whose type
/// names a type variable of its class, so the assignment is unchecked (JLS
/// 4.8).
fn field_assigned_through_raw<'db>(
    ctx: &InferenceContext<'db>,
    target: ExprId<'db>,
    receiver: ExprId<'db>,
) -> Option<vlie_salsa::TypeId<'db>> {
    if denotes_type(ctx, receiver) {
        return None;
    }
    let InferTy::Resolved(receiver_ty) = ctx.expr_ty(receiver) else {
        return None;
    };
    if !is_raw(ctx, receiver_ty) {
        return None;
    }
    let (owner, index) = ctx
        .in_progress
        .field_resolutions
        .get(target)
        .copied()
        .flatten()?;
    if ctx
        .type_decl(owner)
        .member(ctx.db, index)
        .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC))
    {
        return None;
    }
    let InferTy::Resolved(declared) = super::resolve::member_type_from_index(ctx, owner, index)
    else {
        return None;
    };
    declared
        .mentions_type_param_of(ctx.db, owner)
        .then_some(owner)
}

fn call_on_raw_type<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    receiver: ExprId<'db>,
) -> bool {
    // `Optional.of(x)` names the class, not a raw value of it, and a static
    // method can't name the class's type variables (JLS 8.1.3).
    if denotes_type(ctx, receiver) {
        return false;
    }
    let InferTy::Resolved(receiver_ty) = ctx.expr_ty(receiver) else {
        return false;
    };
    let Some((owner, index)) = ctx
        .in_progress
        .call_resolutions
        .get(call)
        .copied()
        .flatten()
    else {
        return false;
    };
    let decl = ctx.type_decl(owner);
    if decl
        .member(ctx.db, index)
        .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC))
    {
        return false;
    }
    // javac asks the receiver's supertype at the member's class
    // (`types.asOuterSuper(site, sym.owner).isRaw()`), which is raw only when
    // that class is generic and the receiver is raw or reaches it through a
    // supertype some class on the way names raw: `super.visit(n, d)` in a
    // class whose superclass `implements JavaVisitor` raw. A member a
    // non-generic class or interface declares, as `CtElement`'s or
    // `AccessibleObject`'s `isAnnotationPresent` through a raw
    // `Constructor`, is no member of a raw type whatever the receiver.
    if !super::overload::member_of_raw_type(ctx, owner, receiver_ty) {
        return false;
    }
    let (params, own) = member_signature_refs(ctx, owner, index);
    let variables: Vec<vlie_def::Name> = decl
        .type_params(ctx.db)
        .iter()
        .map(|p| p.name.clone())
        .chain(own)
        .collect();
    // javac's `Attr.checkMethod` warns when a parameter type differs from its
    // erasure: it names a type variable of the class or of the method, or has
    // type arguments, `<?>` included.
    params
        .iter()
        .any(|t| names_variable(t, &variables) || has_type_arguments(t))
}

/// Whether the constructor an explicit `super(...)` or a creation selected
/// is a member of a raw type whose parameters differ from their erasure, as
/// javac's `Attr.checkMethod` checks a constructor like a method: `site` is
/// the class the invocation runs in for `super(...)`, whose view of the
/// superclass is raw when its `extends` clause names it raw, or the created
/// type, raw when written without arguments or a diamond.
fn constructor_of_raw_type<'db>(
    ctx: &InferenceContext<'db>,
    invocation: ExprId<'db>,
    site: vlie_types::Type<'db>,
) -> bool {
    let Some(&(owner, index)) = ctx.in_progress.constructor_resolutions.get(&invocation) else {
        return false;
    };
    if !super::overload::member_of_raw_type(ctx, owner, site) {
        return false;
    }
    let (params, own) = member_signature_refs(ctx, owner, index);
    let variables: Vec<vlie_def::Name> = ctx
        .type_decl(owner)
        .type_params(ctx.db)
        .iter()
        .map(|p| p.name.clone())
        .chain(own)
        .collect();
    params
        .iter()
        .any(|t| names_variable(t, &variables) || has_type_arguments(t))
}

/// The type whose constructor the creation `id` invokes: the created type,
/// or the supertype an anonymous class's diamond inferred, `None` when it
/// inferred none.
fn constructor_site_type<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
) -> Option<vlie_types::Type<'db>> {
    if let Expr::NewAnonymous {
        anonymous_type_id, ..
    } = &ctx.bwsm.body.exprs[id]
        && crate::supertypes::is_diamond_anonymous(ctx.db, *anonymous_type_id)
    {
        let vlie_salsa::DeclOrigin::Anonymous { anon_index, .. } = anonymous_type_id.origin(ctx.db)
        else {
            return None;
        };
        return ctx
            .in_progress
            .anonymous_supertypes
            .get(&anon_index)
            .copied();
    }
    match ctx.expr_ty(id) {
        InferTy::Resolved(created) => Some(created),
        _ => None,
    }
}

/// Where javac reports about a creation's constructor: an anonymous
/// class's body's `{`, where its implicit constructor invokes the
/// superclass's, or else the creation's `new`.
fn creation_site<'db>(ctx: &InferenceContext<'db>, creation: ExprId<'db>) -> Option<TextRange> {
    let site = ctx.java_sites().creation(&creation)?;
    if matches!(ctx.bwsm.body.exprs[creation], Expr::NewAnonymous { .. }) {
        site.class_body_brace_in_body()
    } else {
        site.new_keyword_in_body()
    }
}

/// The declared parameter types of the member at `index` of `owner` as
/// written, with the names of the type parameters the member declares: a
/// source class's from its item tree, which the declaration provider doesn't
/// serve, and a class file's from its signature.
fn member_signature_refs<'db>(
    ctx: &InferenceContext<'db>,
    owner: vlie_salsa::TypeId<'db>,
    index: u32,
) -> (Box<[vlie_def::TypeRef]>, Vec<vlie_def::Name>) {
    let vlie_salsa::DeclOrigin::Source(file) = owner.origin(ctx.db) else {
        let decl = ctx.type_decl(owner);
        let own = decl
            .member_generic_signature(ctx.db, index)
            .map(|type_params| type_params.iter().map(|p| p.name.clone()).collect())
            .unwrap_or_default();
        return (decl.member_param_type_refs(ctx.db, index), own);
    };
    let Some(sf) = ctx.db.lookup_file(file) else {
        return (Box::new([]), Vec::new());
    };
    let tree = ctx.declarations(sf);
    let (params, type_params) = match vlie_def::class_item_for_fqn(tree, &owner.fqn(ctx.db))
        .and_then(|class| class.members.get(index as usize))
    {
        Some(vlie_def::MemberItem::Method(m)) => (&m.params, &m.type_params),
        Some(vlie_def::MemberItem::Constructor(c)) => (&c.params, &c.type_params),
        _ => return (Box::new([]), Vec::new()),
    };
    (
        params.iter().map(|p| p.type_ref.clone()).collect(),
        type_params.iter().map(|p| p.name.clone()).collect(),
    )
}

/// Whether `t`, or an array's element type, is parameterized.
fn has_type_arguments(t: &vlie_def::TypeRef) -> bool {
    const MAX_DEPTH: usize = 64;
    let mut current = t;
    for _ in 0..MAX_DEPTH {
        match current.unannotated() {
            vlie_def::TypeRef::Named {
                type_args,
                qualifier_args,
                ..
            } => return !type_args.is_empty() || qualifier_args.iter().any(|a| !a.is_empty()),
            vlie_def::TypeRef::Array { element, .. } => current = element,
            _ => return false,
        }
    }
    false
}

fn names_variable(t: &vlie_def::TypeRef, variables: &[vlie_def::Name]) -> bool {
    use vlie_def::TypeRef as T;
    const MAX_DEPTH: usize = 64;
    let mut work = vec![(t, 0usize)];
    while let Some((current, depth)) = work.pop() {
        if depth >= MAX_DEPTH {
            continue;
        }
        match current.unannotated() {
            T::Named {
                qualifier,
                name,
                type_args,
                qualifier_args,
                ..
            } => {
                if qualifier.is_empty() && variables.contains(name) {
                    return true;
                }
                for a in type_args.iter() {
                    work.push((a, depth + 1));
                }
                for qa in qualifier_args.iter() {
                    for a in qa.iter() {
                        work.push((a, depth + 1));
                    }
                }
            }
            T::TypeVariable { name, .. } => {
                if variables.contains(name) {
                    return true;
                }
            }
            T::Array { element, .. } => work.push((element, depth + 1)),
            T::Wildcard {
                bound: Some((_, b)),
            } => work.push((b, depth + 1)),
            _ => {}
        }
    }
    false
}

/// Whether a member access reaches a static member through an expression
/// that denotes a value, not a type.
fn static_through_instance<'db>(
    ctx: &InferenceContext<'db>,
    receiver: ExprId<'db>,
    member: Option<(vlie_salsa::TypeId<'db>, u32)>,
) -> bool {
    let Some((owner, index)) = member else {
        return false;
    };
    if !matches!(
        owner.origin(ctx.db),
        vlie_salsa::DeclOrigin::Source(_) | vlie_salsa::DeclOrigin::Bytecode
    ) {
        return false;
    }
    // `super.a` selects through the `super` variable, which `Attr.visitSelect`
    // reads as a value like `this`, so only a receiver that names a type
    // escapes the warning.
    if denotes_type(ctx, receiver) {
        return false;
    }
    // An enum constant is a static field (JLS 8.9.1).
    ctx.type_decl(owner).member(ctx.db, index).is_some_and(|m| {
        m.modifiers.contains(vlie_def::Modifiers::STATIC)
            || matches!(m.kind, vlie_def::MemberDeclKind::EnumConstant)
    })
}

/// J07017 at each call of an interface's static method through an
/// expression: an interface's static method is invoked only through the
/// interface's name (JLS 15.12.3), so the call is an error, where a class's
/// static method through an expression is only J07007's warning.
fn static_interface_method_calls<'db>(ctx: &InferenceContext<'db>, found: &mut Vec<Diagnostic>) {
    let db = ctx.db;
    let mut calls = Vec::new();
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        let Expr::Call {
            receiver: Some(r), ..
        } = expr
        else {
            continue;
        };
        if denotes_type(ctx, *r) || matches!(ctx.bwsm.body.exprs[*r], Expr::Super { .. }) {
            continue;
        }
        let Some((owner, index)) = ctx.in_progress.call_resolutions.get(id).copied().flatten()
        else {
            continue;
        };
        if !matches!(
            owner.origin(db),
            vlie_salsa::DeclOrigin::Source(_) | vlie_salsa::DeclOrigin::Bytecode
        ) {
            continue;
        }
        let decl = ctx.type_decl(owner);
        if !decl.kind(db).is_interface_like()
            || !decl
                .member(db, index)
                .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC))
        {
            continue;
        }
        let at = ctx
            .bwsm
            .source_map
            .invocation_site_in_body(&id)
            .or_else(|| ctx.bwsm.source_map.member_name_in_body(&id))
            .copied();
        if let Some(at) = at {
            let name = owner
                .fqn(db)
                .class_path
                .last()
                .map(|n| smol_str::SmolStr::new(n.as_str()))
                .unwrap_or_default();
            calls.push(Diagnostic::with_args(
                DiagnosticKind::StaticInterfaceMethodThroughInstance,
                at,
                [name],
            ));
        }
    }
    calls.sort_by_key(|d| (d.range.start(), d.range.end()));
    found.extend(calls);
}

/// J07016 at each static method of an anonymous or local class called
/// through an expression. Such a class has no name to qualify the method
/// with, so javac's `static` category warns apart from J07007. A static
/// field of one is left unchecked: name resolution reads no field of such a
/// class's members by position.
fn static_members_of_unnamed_classes<'db>(
    ctx: &InferenceContext<'db>,
    found: &mut Vec<Diagnostic>,
) {
    let db = ctx.db;
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        let Expr::Call {
            receiver: Some(receiver),
            ..
        } = expr
        else {
            continue;
        };
        let receiver = *receiver;
        let Some((owner, index)) = ctx.in_progress.call_resolutions.get(id).copied().flatten()
        else {
            continue;
        };
        if !matches!(
            owner.origin(db),
            vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. }
        ) {
            continue;
        }
        if denotes_type(ctx, receiver)
            || matches!(ctx.bwsm.body.exprs[receiver], Expr::Super { .. })
        {
            continue;
        }
        let is_static = vlie_hir::local_or_anon_member_method(db, owner, index)
            .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC));
        if is_static && let Some(at) = ctx.member_selection_range(id) {
            found.push(Diagnostic::new(
                DiagnosticKind::StaticMemberOfUnnamedClassThroughInstance,
                at,
            ));
        }
    }
}

/// Whether a member access's receiver names a type or a package rather than
/// a value.
pub(super) fn denotes_type<'db>(ctx: &InferenceContext<'db>, receiver: ExprId<'db>) -> bool {
    ctx.in_progress.is_type_name(receiver)
        || matches!(
            ctx.in_progress.path_resolutions.get(receiver),
            Some(ResolvedName::Type(_) | ResolvedName::Package(_))
        )
}

/// Whether a cast's target is the type its operand already has.
fn redundant_cast<'db>(
    ctx: &InferenceContext<'db>,
    cast: ExprId<'db>,
    operand: ExprId<'db>,
) -> bool {
    // A signature-polymorphic call takes its return descriptor from the cast.
    if ctx
        .in_progress
        .invocations
        .get(&operand)
        .is_some_and(|i| i.polymorphic_signature)
    {
        return false;
    }
    if matches!(
        ctx.bwsm.body.exprs[operand],
        Expr::Lambda { .. } | Expr::MethodRef { .. }
    ) {
        return false;
    }
    // javac compares the operand's captured type with the type the cast
    // names (`Check.checkRedundantCast`), so a cast of a wildcard-typed
    // value, or of a member read through one, is never redundant.
    let InferTy::Resolved(target) = ctx.recorded_ty(cast) else {
        return false;
    };
    // javac passes over a cast whose type carries a type annotation,
    // `(Iterable<@NonNull E>) it` (`Check.checkRedundantCast`'s
    // `ignoreAnnotatedCasts`).
    if cast_type_annotated(ctx, cast) {
        return false;
    }
    match ctx.expr_ty(operand) {
        InferTy::Resolved(from) => {
            // A Java type has no nullness, so a `@Nullable` type argument
            // names the same type (`Types.isSameType`).
            !matches!(from.kind(ctx.db), TypeKind::Never)
                && !from.has_error(ctx.db)
                && !target.has_error(ctx.db)
                && (from.kind(ctx.db) == target.kind(ctx.db)
                    || crate::castability::same(ctx.db, from, target))
        }
        InferTy::IntLiteral => {
            matches!(target.kind(ctx.db), TypeKind::Primitive(PrimitiveType::Int))
        }
        InferTy::LongLiteral => {
            matches!(
                target.kind(ctx.db),
                TypeKind::Primitive(PrimitiveType::Long)
            )
        }
        InferTy::DoubleLiteral => {
            matches!(
                target.kind(ctx.db),
                TypeKind::Primitive(PrimitiveType::Double)
            )
        }
        InferTy::FloatLiteral => {
            matches!(
                target.kind(ctx.db),
                TypeKind::Primitive(PrimitiveType::Float)
            )
        }
        InferTy::Var(_) => false,
    }
}

/// Whether the type a cast writes, before its `)`, holds an annotation.
fn cast_type_annotated<'db>(ctx: &InferenceContext<'db>, cast: ExprId<'db>) -> bool {
    ctx.java_sites().is_annotated_cast(&cast)
}

fn display<'db>(ctx: &InferenceContext<'db>, ty: &InferTy<'db>) -> String {
    match *ty {
        InferTy::Resolved(t) => ctx.type_printer().display_type(t),
        _ => String::new(),
    }
}

/// The primitive type of `expr`, counting a literal's.
fn primitive<'db>(ctx: &InferenceContext<'db>, expr: ExprId<'db>) -> Option<PrimitiveType> {
    match ctx.expr_ty(expr) {
        InferTy::IntLiteral => Some(PrimitiveType::Int),
        InferTy::LongLiteral => Some(PrimitiveType::Long),
        InferTy::FloatLiteral => Some(PrimitiveType::Float),
        InferTy::DoubleLiteral => Some(PrimitiveType::Double),
        InferTy::Resolved(t) => match t.kind(ctx.db) {
            TypeKind::Primitive(p) => Some(*p),
            _ => None,
        },
        InferTy::Var(_) => None,
    }
}

/// Whether converting `from` to `to` loses precision: neither the same type
/// nor a widening (JLS 5.1.2), nor an `int` constant that fits a narrower
/// `byte`, `short` or `char` (JLS 5.2).
fn lossy_conversion<'db>(
    ctx: &InferenceContext<'db>,
    value: ExprId<'db>,
    from: PrimitiveType,
    to: PrimitiveType,
) -> bool {
    use PrimitiveType as P;
    if from == to || matches!(from, P::Boolean) || matches!(to, P::Boolean) {
        return false;
    }
    let rank = |p: P| match p {
        P::Byte => 1,
        P::Short | P::Char => 2,
        P::Int => 3,
        P::Long => 4,
        P::Float => 5,
        P::Double => 6,
        P::Boolean => 0,
    };
    // `char` and `short` don't widen into each other, nor `byte` into `char`.
    let widens = rank(from) < rank(to)
        && !matches!(
            (from, to),
            (P::Short, P::Char) | (P::Char, P::Short) | (P::Byte, P::Char)
        );
    if widens {
        return false;
    }
    let constant_fits = matches!(from, P::Int | P::Short | P::Char | P::Byte)
        && matches!(to, P::Byte | P::Short | P::Char)
        && ctx
            .constant_value(value)
            .as_ref()
            .and_then(constant_int)
            .is_some_and(|v| match to {
                P::Byte => i8::try_from(v).is_ok(),
                P::Short => i16::try_from(v).is_ok(),
                P::Char => u16::try_from(v).is_ok(),
                _ => false,
            });
    !constant_fits
}

fn constant_int(c: &vlie_types::constant::Constant) -> Option<i64> {
    use vlie_types::constant::Constant as C;
    match c {
        C::Int(v) => Some(i64::from(*v)),
        C::Short(v) => Some(i64::from(*v)),
        C::Char(v) => Some(i64::from(*v)),
        C::Byte(v) => Some(i64::from(*v)),
        _ => None,
    }
}

fn primitive_name(p: PrimitiveType) -> &'static str {
    use PrimitiveType as P;
    match p {
        P::Boolean => "boolean",
        P::Byte => "byte",
        P::Short => "short",
        P::Char => "char",
        P::Int => "int",
        P::Long => "long",
        P::Float => "float",
        P::Double => "double",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    fn enable_kinds(db: &mut TestDb, kinds: &[DiagnosticKind]) {
        let config = vlie_salsa::DiagnosticsConfig::new(
            db.db(),
            Default::default(),
            Default::default(),
            kinds
                .iter()
                .map(|kind| (kind.code().to_string(), kind.default_severity()))
                .collect(),
            Default::default(),
            true,
            None,
            None,
        );
        db.db_mut().set_diagnostics_config(config);
    }

    fn add_java_lang_stubs(db: &mut TestDb) {
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public final class String {}");
    }

    #[test]
    fn cast_with_unknown_type_argument_does_not_emit_redundant_cast() {
        let (mut db, sf) = TestDb::single_java(
            "
            interface List<E> {}
            class Use {
                void test(List<Unknown> listOfUnknown) {
                    List<Unknown> x = (List<Unknown>) listOfUnknown;
                }
            }
            ",
        );
        add_java_lang_stubs(&mut db);
        enable_kinds(&mut db, &[DiagnosticKind::RedundantCast]);
        db.seal_workspace();
        let diags: Vec<_> = crate::type_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::RedundantCast)
            .cloned()
            .collect();
        assert!(
            diags.is_empty(),
            "cast involving unresolved type argument must not emit RedundantCast or leak <error>: {diags:?}"
        );
    }

    #[test]
    fn raw_call_with_annotated_type_variable_parameter_emits_unchecked_call() {
        let (mut db, sf) = TestDb::single_java(
            "
            @interface Nullable {}
            class Box<E> {
                void add(@Nullable E e) {}
            }
            class Use {
                void test(Box raw) {
                    raw.add(null);
                }
            }
            ",
        );
        add_java_lang_stubs(&mut db);
        enable_kinds(&mut db, &[DiagnosticKind::UncheckedCallOnRawType]);
        db.seal_workspace();
        let diags: Vec<_> = crate::type_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::UncheckedCallOnRawType)
            .cloned()
            .collect();
        assert_eq!(
            diags.len(),
            1,
            "raw call to void add(@Nullable E e) must emit J09013: {diags:?}"
        );
        let annotated = vlie_def::TypeRef::Annotated {
            annotations: Box::new([vlie_def::Annotation {
                qualifier: None,
                name: vlie_def::Name::new("Nullable"),
                arguments: Box::new([]),
                use_site: None,
            }]),
            outward: 0,
            inner: Box::new(vlie_def::TypeRef::named([], vlie_def::Name::new("E"))),
        };
        assert!(names_variable(&annotated, &[vlie_def::Name::new("E")]));
    }

    #[test]
    fn deeply_nested_ternary_chain_does_not_overflow_stack() {
        let depth = 300;
        let mut expr = String::from("raw");
        for _ in 0..depth {
            expr = format!("(b ? raw : {expr})");
        }
        let source = format!(
            "
            class Box<T> {{}}
            class Use {{
                void test(boolean b, Box raw) {{
                    Box<String> out = {expr};
                }}
            }}
            "
        );
        let (db, sf) = std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                let (mut db, sf) = TestDb::single_java(&source);
                add_java_lang_stubs(&mut db);
                enable_kinds(&mut db, &[DiagnosticKind::UncheckedAssignment]);
                db.seal_workspace();
                for func in vlie_hir::file_functions(db.db(), sf) {
                    let _ = vlie_hir::function_body(db.db(), func);
                }
                (db, sf)
            })
            .expect("spawn warm thread")
            .join()
            .expect("join warm thread");

        std::thread::Builder::new()
            .name("deep-ternary-lint".into())
            .stack_size(4 * 1024 * 1024)
            .spawn(move || {
                let diags = crate::type_diagnostics(db.db(), sf);
                assert!(
                    diags
                        .iter()
                        .any(|d| d.kind == DiagnosticKind::UncheckedAssignment),
                    "expected UncheckedAssignment diagnostics from ternary chain: {diags:?}"
                );
            })
            .expect("spawn inference thread")
            .join()
            .expect("deep ternary chain should not overflow stack");
    }
}
