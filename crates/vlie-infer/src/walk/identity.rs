// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J32006 ValueBasedWhereIdentityExpected where a body gives a value-based
//! class to what expects an object with identity through a type or an
//! argument that inference decides: javac's `Check.checkRequiresIdentity`
//! at an implicitly typed variable, a diamond creation, an argument of a
//! call, a method's explicit type arguments and a method reference's
//! target type (`Attr.visitVarDef`, `visitNewClass`, `visitApply`,
//! `visitReference`).
//!
//! A type the source writes out is the CST check `RequiresIdentityTypeCheck`'s
//! concern, because javac reads it as written. Runs as a post-pass over the
//! typed body, reading the completed expression and binding types and the
//! call, constructor and method reference resolutions, and the sites
//! lowering records for them.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_hir::{Expr, ExprId, JavacSite};
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;
use crate::identity::{
    is_value_based_class, param_requires_identity, type_param_requires_identity,
    value_based_where_identity_expected,
};

const KIND: DiagnosticKind = DiagnosticKind::ValueBasedWhereIdentityExpected;

pub(crate) fn check_requires_identity(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language != Language::Java || !ctx.check_enabled(KIND) {
        return;
    }
    vlie_common::counters::record_check(KIND);
    let mut out = Vec::new();
    implicit_variables(ctx, &mut out);
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        match expr {
            Expr::Call { args, .. } => {
                let resolved = ctx
                    .in_progress
                    .call_resolutions
                    .get(id)
                    .copied()
                    .flatten()
                    .or_else(|| ctx.in_progress.constructor_resolutions.get(&id).copied());
                if let Some((owner, index)) = resolved {
                    arguments(ctx, owner, index, args, &mut out);
                    explicit_type_arguments(ctx, id, owner, index, &mut out);
                }
            }
            Expr::New { args, diamond, .. } => {
                if let Some(&(owner, index)) = ctx.in_progress.constructor_resolutions.get(&id) {
                    arguments(ctx, owner, index, args, &mut out);
                    explicit_type_arguments(ctx, id, owner, index, &mut out);
                }
                if *diamond && let InferTy::Resolved(ty) = ctx.expr_ty(id) {
                    diamond_creation(ctx, id, ty, 1, &mut out);
                }
            }
            Expr::NewAnonymous {
                args,
                anonymous_type_id,
                ..
            } => {
                let constructor = ctx.in_progress.constructor_resolutions.get(&id).copied();
                if let Some((owner, index)) = constructor {
                    arguments(ctx, owner, index, args, &mut out);
                    explicit_type_arguments(ctx, id, owner, index, &mut out);
                }
                let extended =
                    crate::supertypes::anonymous_class_superclass(ctx.db, *anonymous_type_id);
                if let Some(extended) = extended {
                    // The creation names the class, and the anonymous class
                    // extends it, so javac reads a diamond's inferred type
                    // twice (`visitNewClass`, `attribClass`).
                    if crate::supertypes::is_diamond_anonymous(ctx.db, *anonymous_type_id) {
                        diamond_creation(ctx, id, extended, 2, &mut out);
                    }
                    if let Some((owner, index)) = constructor {
                        anonymous_super_call(ctx, id, extended, owner, index, &mut out);
                    }
                }
            }
            Expr::MethodRef { .. } => method_reference(ctx, id, &mut out),
            _ => {}
        }
    }
    ctx.in_progress.diagnostics.extend(out);
}

/// The diagnostic for the value-based class `found`, reported by javac at
/// `at` within `range`, or `None` when `found` holds an unresolved error type.
fn diagnostic<'db>(
    ctx: &InferenceContext<'db>,
    range: TextRange,
    at: TextSize,
    found: Type<'db>,
) -> Option<Diagnostic> {
    if found.has_error(ctx.db) {
        return None;
    }
    let name = ctx.type_printer().display_type(found);
    Some(Diagnostic::with_args(KIND, range, [SmolStr::new(name)]).with_reported_at(at))
}

/// The diagnostic for `found` at the javac site `site`.
fn site_diagnostic<'db>(
    ctx: &InferenceContext<'db>,
    site: JavacSite,
    found: Type<'db>,
) -> Option<Diagnostic> {
    diagnostic(ctx, site.range_in_body(), site.offset_in_body(), found)
}

/// Each local variable, `for` variable, resource and lambda parameter the
/// body declares without a type, `var x` or a lambda's `x`, whose inferred
/// type gives a value-based class to a type parameter that requires
/// identity. javac reports it at the declaration's first token, with the
/// declaration's own `@SuppressWarnings` left out of the lint that decides
/// (`Attr.visitVarDef` checks with the enclosing environment's).
fn implicit_variables(ctx: &InferenceContext<'_>, out: &mut Vec<Diagnostic>) {
    let source_map = &ctx.bwsm.source_map;
    for (binding, _) in ctx.bwsm.body.bindings.iter() {
        let Some(variable) = ctx.java_sites().implicit_variable(&binding) else {
            continue;
        };
        let Some(InferTy::Resolved(ty)) = ctx.binding_types.get(&binding).cloned() else {
            continue;
        };
        if ty.has_error(ctx.db) {
            continue;
        }
        let Some(found) = value_based_where_identity_expected(ctx.db, ctx.view, ty) else {
            continue;
        };
        let first = variable.first_token_in_body();
        let range = source_map
            .binding_name_range_in_body(binding)
            .map_or(first, |name| first.cover(name));
        if let Some(diag) = diagnostic(ctx, range, first.start(), found) {
            out.push(diag.with_suppression_at(variable.scope_start_in_body()));
        }
    }
}

/// Each argument of the call of the method or constructor at `index` of
/// `owner` whose type is a value-based class, passed to a parameter marked
/// `@jdk.internal.RequiresIdentity`; an argument past the last parameter of a
/// variable-arity member is passed to it (`Check.checkRequiresIdentity`).
fn arguments<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u32,
    args: &[ExprId<'db>],
    out: &mut Vec<Diagnostic>,
) {
    let Some((arity, varargs)) = parameter_info(ctx, owner, index) else {
        return;
    };
    if arity == 0 {
        return;
    }
    for (position, &arg) in args.iter().enumerate() {
        let param = if position < arity {
            position
        } else if varargs {
            arity - 1
        } else {
            break;
        };
        if !param_requires_identity(ctx.db, ctx.file, owner, index, param) {
            continue;
        }
        let InferTy::Resolved(ty) = ctx.expr_ty(arg) else {
            continue;
        };
        if ty.has_error(ctx.db) || !is_value_based_class(ctx.db, ctx.view, ty) {
            continue;
        }
        // The body model drops parentheses, which javac's tree keeps and
        // reports at.
        let Some(&site) = ctx.java_sites().argument_site(&arg) else {
            continue;
        };
        if let Some(diag) = site_diagnostic(ctx, site, ty) {
            out.push(diag);
        }
    }
}

/// How many parameters the method or constructor at `index` of `owner`
/// declares, and whether the member is variable-arity.
fn parameter_info(
    ctx: &InferenceContext<'_>,
    owner: TypeId<'_>,
    index: u32,
) -> Option<(usize, bool)> {
    let decl = ctx.type_decl(owner);
    if let Some(member) = decl.member(ctx.db, index) {
        return match &member.kind {
            vlie_def::MemberDeclKind::Method { params, .. }
            | vlie_def::MemberDeclKind::Constructor { params, .. } => {
                let count = decl
                    .member_param_count(ctx.db, index)
                    .unwrap_or(params.len());
                let varargs = member.modifiers.contains(vlie_def::Modifiers::VARARG)
                    || params.last().is_some_and(|p| p.is_vararg);
                Some((count, varargs))
            }
            _ => None,
        };
    }
    if let Some(members) = vlie_hir::local_or_anon_members(ctx.db, owner) {
        return match members.get(index as usize)? {
            vlie_def::MemberItem::Method(m) => {
                let varargs = m.modifiers.contains(vlie_def::Modifiers::VARARG)
                    || m.params
                        .last()
                        .is_some_and(|p| p.modifiers.contains(vlie_def::Modifiers::VARARG));
                Some((m.params.len(), varargs))
            }
            vlie_def::MemberItem::Constructor(c) => {
                let varargs = c.modifiers.contains(vlie_def::Modifiers::VARARG)
                    || c.params
                        .last()
                        .is_some_and(|p| p.modifiers.contains(vlie_def::Modifiers::VARARG));
                Some((c.params.len(), varargs))
            }
            _ => None,
        };
    }
    decl.member_param_count(ctx.db, index)
        .map(|count| (count, false))
}

/// Each explicit type argument of the call, creation or method reference
/// `id` that is a value-based class given to a type parameter of the
/// method or constructor at `index` of `owner` marked
/// `@jdk.internal.RequiresIdentity` (`Check.checkIfTypeParamsRequiresIdentity`).
fn explicit_type_arguments<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
    owner: TypeId<'db>,
    index: u32,
    out: &mut Vec<Diagnostic>,
) {
    let Some(arguments) = ctx.java_sites().explicit_type_arguments(&id) else {
        return;
    };
    let Some(type_params) = vlie_hir::method_type_param_owner(ctx.db, ctx.file, owner, index)
    else {
        return;
    };
    for argument in arguments.iter() {
        if !type_param_requires_identity(ctx.db, ctx.view, type_params, argument.index) {
            continue;
        }
        let ty = super::resolve::resolve_type_ref_in_body_scope(
            ctx,
            &argument.type_ref,
            ctx.expr_position(id),
        );
        if ty.has_error(ctx.db) || !is_value_based_class(ctx.db, ctx.view, ty) {
            continue;
        }
        if let Some(diag) = site_diagnostic(ctx, argument.site, ty) {
            out.push(diag);
        }
    }
}

/// A diamond creation `id` whose inferred class type `ty` gives a
/// value-based class to a type parameter that requires identity, reported
/// `times` times at the diamond's `<`.
fn diamond_creation<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
    ty: Type<'db>,
    times: usize,
    out: &mut Vec<Diagnostic>,
) {
    if ty.has_error(ctx.db) {
        return;
    }
    let Some(found) = value_based_where_identity_expected(ctx.db, ctx.view, ty) else {
        return;
    };
    let Some(class_type) = ctx.java_sites().creation(&id).and_then(|c| c.class_type) else {
        return;
    };
    for _ in 0..times {
        if let Some(diag) = site_diagnostic(ctx, class_type, found) {
            out.push(diag);
        }
    }
}

/// The call of the superclass constructor at `index` of `owner` that the
/// constructor javac gives the anonymous class created by `id` makes,
/// passing its own parameters, which take the types of that constructor's
/// parameters as a member of the extended class type `extended`: one of
/// them that is a value-based class, passed to a parameter marked
/// `@jdk.internal.RequiresIdentity`, is reported at the class body, where
/// javac places that constructor (`Attr.visitNewClass`).
fn anonymous_super_call<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
    extended: Type<'db>,
    owner: TypeId<'db>,
    index: u32,
    out: &mut Vec<Diagnostic>,
) {
    if extended.has_error(ctx.db) {
        return;
    }
    let Some(declared) = super::candidate::Candidate::of(
        ctx,
        &vlie_resolve::ResolvedName::Member {
            owner,
            member_index: index,
        },
        super::candidate::Site::Declared,
    ) else {
        return;
    };
    let declared = declared.params;
    let Some((body, at)) = ctx
        .java_sites()
        .creation(&id)
        .and_then(|c| c.class_body_in_body())
    else {
        return;
    };
    // The extended class's arguments, each a type and never a wildcard,
    // which a creation's class type can't have (JLS 15.9).
    let args: Option<Vec<Type<'db>>> = match extended.kind(ctx.db) {
        TypeKind::Applied { base, args, .. } if *base == owner => args
            .iter()
            .map(|a| match a {
                TypeArg::Invariant(t) => Some(*t),
                _ => None,
            })
            .collect(),
        _ => None,
    };
    let Some(args) = args else {
        return;
    };
    for (param, declared) in declared.into_iter().enumerate() {
        if !param_requires_identity(ctx.db, ctx.file, owner, index, param) {
            continue;
        }
        let ty = crate::context::substitute_owner_type_params(ctx.db, owner, declared, &args, None);
        if ty.has_error(ctx.db) || !is_value_based_class(ctx.db, ctx.view, ty) {
            continue;
        }
        if let Some(diag) = diagnostic(ctx, body, at, ty) {
            out.push(diag);
        }
    }
}

/// A method reference `id` whose target type gives a value-based class to a
/// type parameter that requires identity, reported at its qualifier, and
/// each explicit type argument that is a value-based class given to a type
/// parameter of the method it refers to that requires identity
/// (`Attr.visitReference`).
fn method_reference<'db>(ctx: &InferenceContext<'db>, id: ExprId<'db>, out: &mut Vec<Diagnostic>) {
    let Some(site) = ctx.java_sites().method_ref(&id) else {
        return;
    };
    if let InferTy::Resolved(target) = ctx.expr_ty(id)
        && !target.has_error(ctx.db)
        && let Some(found) = value_based_where_identity_expected(ctx.db, ctx.view, target)
        && let Some(qualifier) = site.qualifier
        && let Some(diag) = site_diagnostic(ctx, qualifier, found)
    {
        out.push(diag);
    }
    if let Some(Some((owner, index))) = ctx.in_progress.method_ref_resolutions.get(id).copied() {
        explicit_type_arguments(ctx, id, owner, index, out);
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;
    use vlie_salsa::TestDb;

    fn enable_identity(db: &mut TestDb) {
        let kind = DiagnosticKind::ValueBasedWhereIdentityExpected;
        let config = vlie_salsa::DiagnosticsConfig::new(
            db.db(),
            Default::default(),
            Default::default(),
            std::collections::BTreeMap::from([(kind.code().to_string(), kind.default_severity())]),
            Default::default(),
            true,
            None,
            None,
        );
        db.db_mut().set_diagnostics_config(config);
    }

    #[test]
    fn non_varargs_extra_argument_does_not_report_identity_warning() {
        let (mut db, sf) = TestDb::single_java(
            "
            @jdk.internal.ValueBased
            final class Vb {}

            class Use {
                void fixed(@jdk.internal.RequiresIdentity Object o) {}
                void variadic(@jdk.internal.RequiresIdentity Object... os) {}

                void test(Object ok, Vb vb) {
                    fixed(ok, vb);
                    variadic(ok, vb);
                }
            }
            ",
        );
        db.add_java("package java.lang; public class Object {}");
        enable_identity(&mut db);
        db.seal_workspace();
        let diags: Vec<_> = crate::type_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::ValueBasedWhereIdentityExpected)
            .cloned()
            .collect();
        assert_eq!(
            diags.len(),
            1,
            "expected only variadic call to warn: {diags:?}"
        );
    }

    #[test]
    fn error_typed_value_based_does_not_leak_error_in_diagnostic() {
        let (mut db, sf) = TestDb::single_java(
            "
            @jdk.internal.ValueBased
            final class Vb<T> {}

            class Use {
                void fixed(@jdk.internal.RequiresIdentity Object o) {}

                void test(Vb<Unknown> vb) {
                    fixed(vb);
                }
            }
            ",
        );
        db.add_java("package java.lang; public class Object {}");
        enable_identity(&mut db);
        db.seal_workspace();
        let diags: Vec<_> = crate::type_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::ValueBasedWhereIdentityExpected)
            .cloned()
            .collect();
        assert!(
            diags.is_empty(),
            "error-tainted type must not emit J32006 with <error>: {diags:?}"
        );
    }
}
