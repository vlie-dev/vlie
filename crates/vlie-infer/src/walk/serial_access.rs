// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J31015 and J31016: a member a serializable lambda or class uses that
//! deserialization may not reach (`Check.checkAccessFromSerializableElement`).
//!
//! javac checks each name and member selection javac attributes inside a
//! serializable lambda or method reference, one whose target type is a
//! subtype of `java.io.Serializable`, and, under `-XDwarnOnAccessToMembers`,
//! inside a serializable anonymous class. A use is reported when the member
//! is a field or method whose owner isn't serializable, and the member or a
//! class enclosing it isn't public. In a lambda only a
//! member of a platform package counts, one under `java.`, `javax.` or
//! `sun.`, or with `.internal.` in its name (J31015, lint `serial`); in a
//! class every such member does (J31016).
//!
//! Runs as a post-pass over the typed body, reading the completed call,
//! field and path resolutions and the lambdas' target types.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_def::Visibility;
use vlie_hir::{Expr, ExprId};
use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{InferTy, Type, TypeKind};

use crate::context::InferenceContext;

pub(crate) fn check_serializable_access(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language != Language::Java {
        return;
    }
    let lambda_kind = DiagnosticKind::AccessToMemberFromSerializableLambda;
    let element_kind = DiagnosticKind::AccessToMemberFromSerializableElement;
    // `-XDwarnOnAccessToMembers` turns the `serial` lint on for this check.
    let element = ctx.check_enabled(element_kind);
    let lambda = element || ctx.check_enabled(lambda_kind);
    if !lambda {
        return;
    }
    vlie_common::counters::record_check(lambda_kind);
    if element {
        vlie_common::counters::record_check(element_kind);
    }
    // The serializable lambdas and method references, inside which a use
    // reads as a lambda's; a nested lambda or class inherits the context.
    let casts: FxHashMap<ExprId<'_>, ExprId<'_>> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(id, e)| match e {
            Expr::Cast { expr: operand, .. } => Some((*operand, id)),
            _ => None,
        })
        .collect();
    let mut serializable_cache = FxHashMap::default();
    let serializable_functions: FxHashSet<ExprId<'_>> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, Expr::Lambda { .. } | Expr::MethodRef { .. }))
        .filter(|(id, _)| targets_serializable(ctx, &casts, *id, &mut serializable_cache))
        .map(|(id, _)| id)
        .collect();
    ctx.serializable_functions = serializable_functions;
    let lambdas: Vec<rowan::TextRange> = ctx
        .serializable_functions
        .iter()
        .map(|&id| ctx.expr_diagnostic_range(id))
        .filter(|range| !range.is_empty())
        .collect();
    let entry = entry_context(ctx, &mut serializable_cache);
    let in_serializable_class = element && entry.serializable;
    if lambdas.is_empty() && !in_serializable_class && !entry.lambda {
        return;
    }
    let mut out = Vec::new();
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        let Some((owner, index, name)) = used_member(ctx, id, expr) else {
            continue;
        };
        let at = ctx.expr_diagnostic_range(id);
        if at.is_empty() {
            continue;
        }
        let in_lambda = entry.lambda || lambdas.iter().any(|l| l.contains_range(at));
        if !in_lambda && !in_serializable_class {
            continue;
        }
        if is_serializable(ctx, owner, &mut serializable_cache)
            || !effectively_non_public(ctx, owner, index)
        {
            continue;
        }
        let kind = if in_lambda {
            if !restricted_package(&owner.fqn(ctx.db).package) {
                continue;
            }
            lambda_kind
        } else {
            element_kind
        };
        // javac reports a selection at its `.`, the position of its tree.
        let sites = &ctx.bwsm.source_map;
        let selected = match expr {
            Expr::FieldAccess { .. } => sites.selection_site_in_body(&id),
            Expr::Call { .. } => sites.method_selection_site_in_body(&id),
            _ => None,
        };
        let diagnostic = Diagnostic::with_args(kind, at, [name]);
        out.push(match selected {
            Some(dot) => diagnostic.with_reported_at(dot.start()),
            None => diagnostic,
        });
    }
    ctx.in_progress.diagnostics.extend(out);
}

/// The member a use names: a called method, a referenced method, a selected
/// field, or a field named alone. A local, a parameter, `this` and `super`
/// name none.
fn used_member<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
    expr: &Expr<'db>,
) -> Option<(TypeId<'db>, u32, SmolStr)> {
    let named = |(owner, index): (TypeId<'db>, u32)| {
        let name = match owner.origin(ctx.db) {
            vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. } => {
                vlie_hir::local_or_anon_members(ctx.db, owner)?
                    .get(index as usize)
                    .and_then(|m| match m {
                        vlie_def::MemberItem::Method(m) => Some(SmolStr::new(m.name.as_str())),
                        vlie_def::MemberItem::Field(f) => Some(SmolStr::new(f.name.as_str())),
                        _ => None,
                    })?
            }
            _ => ctx
                .type_decl(owner)
                .member(ctx.db, index)
                .map(|m| SmolStr::new(m.name.as_str()))?,
        };
        Some((owner, index, name))
    };
    match expr {
        Expr::Call { .. } => ctx
            .in_progress
            .call_resolutions
            .get(id)
            .copied()
            .flatten()
            .and_then(named),
        Expr::FieldAccess { .. } => ctx
            .in_progress
            .field_resolutions
            .get(id)
            .copied()
            .flatten()
            .and_then(named),
        Expr::MethodRef { method_name, .. } if method_name != "new" => ctx
            .in_progress
            .method_ref_resolutions
            .get(id)
            .copied()
            .flatten()
            .and_then(named),
        Expr::Path(_) => match ctx.in_progress.path_resolutions.get(id) {
            Some(ResolvedName::Member {
                owner,
                member_index,
            }) => named((*owner, *member_index)),
            _ => None,
        },
        _ => None,
    }
}

/// Whether the target type of the lambda or method reference `id` is a
/// subtype of `java.io.Serializable` (`Resolve.isSerializable`): the type of
/// the cast it is the operand of, an intersection such as
/// `Runnable & Serializable` included, or else the functional interface
/// type inference typed it against.
fn targets_serializable<'db>(
    ctx: &InferenceContext<'db>,
    casts: &FxHashMap<ExprId<'db>, ExprId<'db>>,
    id: ExprId<'db>,
    cache: &mut FxHashMap<TypeId<'db>, bool>,
) -> bool {
    let cast_target = casts
        .get(&id)
        .and_then(|&cast| match ctx.in_progress.expr_tys.get(cast) {
            Some(InferTy::Resolved(t)) => Some(*t),
            _ => None,
        });
    let Some(ty) = cast_target.or_else(|| ctx.functional_targets.get(&id).copied()) else {
        return false;
    };
    let mut serializable = |ty: Type<'db>| match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => is_serializable(ctx, *base, cache),
        _ => false,
    };
    match ty.kind(ctx.db) {
        TypeKind::Intersection(parts) => parts.iter().any(|&part| serializable(part)),
        _ => serializable(ty),
    }
}

/// The context javac attributes a body in, as far as this check reads it.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
struct EntryContext {
    /// `AttrContext.isSerializable`: the body's class, or a class a local or
    /// anonymous class around it is declared in, is serializable.
    serializable: bool,
    /// `AttrContext.isSerializableLambda`: a local or anonymous class around
    /// the body is declared inside a serializable lambda.
    lambda: bool,
}

/// The context the body starts in. javac's `Attr.attribClass` marks the
/// environment of a serializable class, and a local or anonymous class takes
/// a copy of the environment where it is declared, lambda included, so the
/// context passes inward through every local and anonymous class. A member
/// class gets its environment from `Enter`, before any of this is set, so
/// the walk stops at the class the item tree declares.
fn entry_context<'db>(
    ctx: &InferenceContext<'db>,
    cache: &mut FxHashMap<TypeId<'db>, bool>,
) -> EntryContext {
    let db = ctx.db;
    let mut entry = EntryContext::default();
    let mut func = ctx.func;
    while let Some(step) = func.inner_step(db) {
        let parent = func.parent(db);
        let parent_body = vlie_hir::function_body(db, parent);
        let (class, site) = match step.class {
            vlie_hir::InnerClass::Anonymous(index) => (
                Some(vlie_hir::anonymous_class_type_id(db, parent, index)),
                parent_body
                    .body
                    .anonymous_classes
                    .get(index as usize)
                    .and_then(|info| info.declaration_site.as_ref())
                    .map(|site| site.range_in_body()),
            ),
            vlie_hir::InnerClass::Local(index) => (
                vlie_hir::local_class_type_id(db, &parent_body.body, parent, index),
                parent_body
                    .body
                    .local_classes
                    .get(index as usize)
                    .map(|info| info.declaration_site.range_in_body()),
            ),
        };
        if class.is_some_and(|class| is_serializable(ctx, class, cache)) {
            entry.serializable = true;
        }
        if let Some(site) = site {
            let parent_inference = crate::inference_cyclic(db, parent);
            let in_lambda = parent_inference.serializable_functions().iter().any(|&id| {
                parent_body
                    .source_map
                    .expr_source(id)
                    .and_then(|ptr| ptr.as_ref())
                    .is_some_and(|ptr| ptr.contains_range_in_body(site))
            });
            if in_lambda {
                entry.serializable = true;
                entry.lambda = true;
                return entry;
            }
        }
        func = parent;
    }
    // Every body on the path shares the item-tree member, whose class this is.
    if super::resolve::enclosing_owner_type_id(ctx)
        .is_some_and(|class| is_serializable(ctx, class, cache))
    {
        entry.serializable = true;
    }
    entry
}

/// Whether `class` is `java.io.Serializable` or a subtype of it, memoized in
/// `cache` for the duration of the check.
fn is_serializable<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    cache: &mut FxHashMap<TypeId<'db>, bool>,
) -> bool {
    if let Some(&cached) = cache.get(&class) {
        return cached;
    }
    let mut seen = FxHashSet::default();
    let mut stack = vec![class];
    let mut found = false;
    while let Some(current) = stack.pop() {
        if !seen.insert(current) {
            continue;
        }
        if let Some(&cached) = cache.get(&current) {
            if cached {
                found = true;
                break;
            }
            continue;
        }
        if current.is(ctx.db, vlie_salsa::WellKnownType::JavaIoSerializable) {
            found = true;
            break;
        }
        // A local or anonymous class's supertypes come from its lowering.
        stack.extend(crate::supertypes::direct_supertypes(
            ctx.db, ctx.view, current,
        ));
    }
    if found {
        cache.insert(class, true);
    } else {
        for tid in seen {
            cache.insert(tid, false);
        }
    }
    found
}

/// Whether the member, or a class enclosing it, isn't public
/// (`Check.isEffectivelyNonPublic`). javac exempts a symbol of its root
/// package, which no class belongs to: the unnamed package is another
/// package, so a member there counts.
fn effectively_non_public(ctx: &InferenceContext<'_>, owner: TypeId<'_>, index: u32) -> bool {
    if matches!(
        owner.origin(ctx.db),
        vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. }
    ) {
        return true;
    }
    let owner_decl = ctx.type_decl(owner);
    let member_public = owner_decl
        .member(ctx.db, index)
        .is_some_and(|m| m.visibility == Visibility::Public);
    if !member_public {
        return true;
    }
    if owner_decl.visibility(ctx.db) != Visibility::Public {
        return true;
    }
    let fqn = owner.fqn(ctx.db);
    let Some((first, rest)) = fqn.class_path.split_first() else {
        return true;
    };
    let Some((_, middle)) = rest.split_last() else {
        return false;
    };
    // Walk the classes enclosing the owner, outermost first; `owner` itself
    // was already checked above.
    let Some(mut current) = vlie_def::resolve_type_id_from(ctx.db, ctx.file, &fqn.package, first)
    else {
        return false;
    };
    if ctx.type_decl(current).visibility(ctx.db) != Visibility::Public {
        return true;
    }
    for segment in middle {
        let Some(next) = vlie_def::declared_nested_type_id_in(ctx.db, ctx.view, current, segment)
        else {
            break;
        };
        if ctx.type_decl(next).visibility(ctx.db) != Visibility::Public {
            return true;
        }
        current = next;
    }
    false
}

/// Whether `package` is one javac restricts a serializable lambda's access
/// to (`Check.belongsToRestrictedPackage`).
fn restricted_package(package: &str) -> bool {
    package.starts_with("java.")
        || package.starts_with("javax.")
        || package.starts_with("sun.")
        || package.contains(".internal.")
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;
    use vlie_salsa::TestDb;

    fn enable_serial_access(db: &mut TestDb) {
        let kinds = [
            DiagnosticKind::AccessToMemberFromSerializableLambda,
            DiagnosticKind::AccessToMemberFromSerializableElement,
        ];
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

    fn add_serial_stubs(db: &mut TestDb) {
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public interface Runnable { void run(); }");
        db.add_java("package java.io; public interface Serializable {}");
    }

    #[test]
    fn serializable_method_reference_reports_non_public_member_access() {
        let (mut db, sf) = TestDb::single_java(
            "
            package java.util;
            import java.io.Serializable;

            public class Foo {
                static void nonPublicMethod() {}

                void test() {
                    Runnable r = (Runnable & Serializable) Foo::nonPublicMethod;
                }
            }
            ",
        );
        add_serial_stubs(&mut db);
        enable_serial_access(&mut db);
        db.seal_workspace();
        let diags: Vec<_> = crate::type_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| {
                matches!(
                    d.kind,
                    DiagnosticKind::AccessToMemberFromSerializableLambda
                        | DiagnosticKind::AccessToMemberFromSerializableElement
                )
            })
            .cloned()
            .collect();
        assert!(
            !diags.is_empty(),
            "expected J31015/J31016 on serializable method reference Foo::nonPublicMethod"
        );
    }

    #[test]
    fn anonymous_and_local_owner_members_do_not_panic() {
        let (mut db, sf) = TestDb::single_java(
            "
            package p;
            import java.io.Serializable;

            public class Host implements Serializable {
                void test() {
                    class Local {
                        public void helper() {}
                    }
                    Local local = new Local();
                    local.helper();
                    var anon = new Object() {
                        public void ping() {}
                    };
                    anon.ping();
                }
            }
            ",
        );
        add_serial_stubs(&mut db);
        enable_serial_access(&mut db);
        db.seal_workspace();
        let diags = crate::type_diagnostics(db.db(), sf);
        assert!(
            diags
                .iter()
                .any(|d| d.kind == DiagnosticKind::AccessToMemberFromSerializableElement),
            "expected J31016 for local/anonymous non-public member access: {diags:?}"
        );
    }
}
