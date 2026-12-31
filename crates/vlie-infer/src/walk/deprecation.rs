// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The use of a deprecated member or type in a body (JLS 9.6.4.6):
//! `ForRemovalApiUse` (J30001) for one deprecated for removal, javac's
//! `removal` warning, on by default, and `DeprecatedApiUse` (J30002) for an
//! ordinary deprecation, javac's `deprecation` warning, off by default.
//!
//! Runs as a post-pass over the typed body, reading the completed call,
//! field, constructor and path resolutions. JLS 9.6.4.6 exempts a use inside
//! the outermost class that declares the deprecated element, and an ordinary
//! deprecation used inside a declaration that is itself deprecated. A type
//! named in a declaration or a type position is the CST check
//! `DeprecatedTypeUseCheck`'s concern.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_def::Deprecation;
use vlie_hir::{Expr, ExprId};
use vlie_resolve::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::{InferTy, TypeKind};

use crate::context::InferenceContext;

/// What a use names: a member of an owner, with its label, or a type.
enum Used<'db> {
    Member(TypeId<'db>, u32, SmolStr),
    Constructor(TypeId<'db>, u32),
    Type(TypeId<'db>),
}

pub(crate) fn check_deprecated_uses(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language != Language::Java {
        return;
    }
    if ctx.check_enabled(DiagnosticKind::RestrictedMethodUse) {
        vlie_common::counters::record_check(DiagnosticKind::RestrictedMethodUse);
        report_restricted(ctx);
    }
    let removal = ctx.check_enabled(DiagnosticKind::ForRemovalApiUse);
    let ordinary = ctx.check_enabled(DiagnosticKind::DeprecatedApiUse);
    for (kind, on) in [
        (DiagnosticKind::ForRemovalApiUse, removal),
        (DiagnosticKind::DeprecatedApiUse, ordinary),
    ] {
        if on {
            vlie_common::counters::record_check(kind);
        }
    }
    // A preview API is an error to use unless the module enables preview
    // features (JLS 1.5), so this check is no warning to turn off.
    let preview_disabled =
        !vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db)).java_preview;
    // A reflective preview API is a `preview` lint warning (`Check.checkPreview`).
    let reflective = ctx.check_enabled(DiagnosticKind::PreviewApiReflectiveUse);
    if reflective {
        vlie_common::counters::record_check(DiagnosticKind::PreviewApiReflectiveUse);
    }
    let preview_checked = preview_disabled || reflective;
    let auxiliary = ctx.check_enabled(DiagnosticKind::AuxiliaryClassUse);
    let unreadable = ctx.check_enabled(DiagnosticKind::ClassFileUnreadable);
    let unloadable = ctx.check_enabled(DiagnosticKind::CannotAccessClassFile);
    let profile = vlie_salsa::compact_profile_of(ctx.db, ctx.func.file(ctx.db));
    let proprietary = ctx.check_enabled(DiagnosticKind::InternalProprietaryApiUse);
    if !removal
        && !ordinary
        && !preview_checked
        && !auxiliary
        && !unreadable
        && !unloadable
        && !proprietary
        && profile.is_none()
    {
        return;
    }
    let uses = uses(ctx);
    if unreadable {
        vlie_common::counters::record_check(DiagnosticKind::ClassFileUnreadable);
        report_unreadable(ctx, &uses);
    }
    if unloadable {
        vlie_common::counters::record_check(DiagnosticKind::CannotAccessClassFile);
        report_unloadable(ctx, &uses);
    }
    if auxiliary {
        vlie_common::counters::record_check(DiagnosticKind::AuxiliaryClassUse);
        report_auxiliary_qualifiers(ctx, &uses);
    }
    if let Some(profile) = profile {
        report_not_in_profile(ctx, &uses, profile);
    }
    if proprietary {
        vlie_common::counters::record_check(DiagnosticKind::InternalProprietaryApiUse);
        report_proprietary(ctx, &uses);
    }
    if !removal && !ordinary && !preview_checked {
        return;
    }
    let ordinary = ordinary && !use_site_deprecated(ctx);
    let check_deprecation = removal || ordinary;
    for (id, used) in uses {
        if preview_checked {
            report_preview_api(ctx, id, &used, preview_disabled, reflective);
        }
        if !check_deprecation {
            continue;
        }
        let (owner, deprecation, label, class) = match &used {
            Used::Member(owner, index, label) => (
                *owner,
                ctx.type_decl(*owner).member_deprecation(ctx.db, *index),
                label.clone(),
                qualified_name(ctx, *owner),
            ),
            Used::Constructor(owner, index) => {
                let class = qualified_name(ctx, *owner);
                (
                    *owner,
                    ctx.type_decl(*owner).member_deprecation(ctx.db, *index),
                    SmolStr::from(format!("{class}()")),
                    class,
                )
            }
            Used::Type(tid) => (
                *tid,
                ctx.type_decl(*tid).deprecation(ctx.db),
                qualified_name(ctx, *tid),
                SmolStr::new(tid.fqn(ctx.db).package.as_str()),
            ),
        };
        let kind = match deprecation {
            Deprecation::ForRemoval if removal => DiagnosticKind::ForRemovalApiUse,
            Deprecation::Deprecated if ordinary => DiagnosticKind::DeprecatedApiUse,
            _ => continue,
        };
        if same_outermost_class(ctx, owner) {
            continue;
        }
        let Some(at) = use_range(ctx, id, &used) else {
            continue;
        };
        ctx.in_progress
            .diagnostics
            .push(Diagnostic::with_args(kind, at, [label, class]));
    }
    if check_deprecation {
        report_inferred_variable_types(ctx, removal, ordinary);
    }
}

/// J30001 and J30002 for a deprecated class in the type javac infers for a
/// variable whose declaration names none: a lambda parameter written bare
/// or as `var`, and an enhanced `for` variable written as `var`. javac's
/// `Attr.visitLambda` and `Attr.visitForeachLoop` give such a variable a
/// type tree made from the inferred type at the variable's position, the
/// name of a bare lambda parameter or the `var`, and attribute it, so
/// `Check.checkDeprecated` warns for each class the type names, its type
/// arguments' and array element types' included. A local `var` with an
/// initializer gets no such tree (`Attr.visitVarDef`), so it warns of
/// nothing.
fn report_inferred_variable_types(ctx: &mut InferenceContext<'_>, removal: bool, ordinary: bool) {
    let sites = std::sync::Arc::clone(ctx.sites());
    for &(binding, at) in sites.java().inferred_type_variables_in_body().iter() {
        let Some(ty) = ctx
            .binding_types
            .get(&binding)
            .map(|t| ctx.table.resolve_completely(t.clone(), None, ctx.db))
        else {
            continue;
        };
        let mut classes = Vec::new();
        named_classes(ctx, ty, &mut classes);
        for tid in classes {
            if !reliable_index(ctx, tid) || same_outermost_class(ctx, tid) {
                continue;
            }
            let kind = match ctx.type_decl(tid).deprecation(ctx.db) {
                Deprecation::ForRemoval if removal => DiagnosticKind::ForRemovalApiUse,
                Deprecation::Deprecated if ordinary => DiagnosticKind::DeprecatedApiUse,
                _ => continue,
            };
            let label = qualified_name(ctx, tid);
            let package = SmolStr::new(tid.fqn(ctx.db).package.as_str());
            ctx.in_progress
                .diagnostics
                .push(Diagnostic::with_args(kind, at, [label, package]));
        }
    }
}

/// Each class `ty` names, once, in order: a member class's enclosing
/// classes, outermost first, and its own, then its type arguments' and
/// wildcard bounds', and an array's element type's. javac's
/// `TreeMaker.Type` writes a member class as a selection from its enclosing
/// class, `Task.Complete`, and attributing the selection checks each class
/// it names, so a member class of a deprecated class names that class.
fn named_classes<'db>(
    ctx: &InferenceContext<'db>,
    ty: vlie_types::Type<'db>,
    out: &mut Vec<TypeId<'db>>,
) {
    const MAX_DEPTH: usize = 64;
    let mut visited = rustc_hash::FxHashSet::default();
    let mut seen_tids = rustc_hash::FxHashSet::default();
    let mut work = vec![(ty, 0usize)];
    while let Some((current, depth)) = work.pop() {
        if depth >= MAX_DEPTH || !visited.insert(current) {
            continue;
        }
        match current.kind(ctx.db) {
            TypeKind::Applied { base, args, .. } => {
                let mut selected = vec![*base];
                let mut enclosing_seen = rustc_hash::FxHashSet::default();
                enclosing_seen.insert(*base);
                while selected.len() < MAX_DEPTH
                    && let Some(enclosing) = selected.last().and_then(|tid| {
                        vlie_def::enclosing_class_type_id_in(ctx.db, ctx.view, *tid)
                    })
                {
                    if !enclosing_seen.insert(enclosing) {
                        break;
                    }
                    selected.push(enclosing);
                }
                for tid in selected.into_iter().rev() {
                    if seen_tids.insert(tid) {
                        out.push(tid);
                    }
                }
                for arg in args.iter().rev() {
                    if let vlie_types::TypeArg::Invariant(t)
                    | vlie_types::TypeArg::Covariant(t)
                    | vlie_types::TypeArg::Contravariant(t) = arg
                    {
                        work.push((*t, depth + 1));
                    }
                }
            }
            TypeKind::Array(element) => work.push((*element, depth + 1)),
            _ => {}
        }
    }
}

/// The `ClassFileUnreadable` error at each use of a class whose class file
/// javac rejects (`ClassReader` throws `BadClassFile`, which javac reports as
/// `cant.access` where it first completes the class): a type a path names,
/// or the owner of a member or constructor a body uses. A type position is
/// the CST check `DeprecatedTypeUseCheck`'s concern.
fn report_unreadable<'db>(ctx: &mut InferenceContext<'db>, uses: &[(ExprId<'db>, Used<'db>)]) {
    for (id, used) in uses {
        // The class is reported where its name is written: a member's
        // qualifier is a use of its own type, which `uses` lists apart.
        let tid = match used {
            Used::Type(tid) | Used::Constructor(tid, _) => *tid,
            Used::Member(..) => continue,
        };
        let Some(reason) = vlie_def::class_file_unreadable(ctx.db, tid, ctx.func.file(ctx.db))
        else {
            continue;
        };
        let at = ctx.expr_diagnostic_range(*id);
        if at.is_empty() {
            continue;
        }
        let name = qualified_name(ctx, tid);
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::ClassFileUnreadable,
            at,
            [name, reason],
        ));
    }
}

/// J04005 at each expression naming a class whose class file javac can't
/// load. A type position, a creation's class included, is
/// `ClassFileAccessCheck`'s concern.
fn report_unloadable<'db>(ctx: &mut InferenceContext<'db>, uses: &[(ExprId<'db>, Used<'db>)]) {
    let from = ctx.func.file(ctx.db);
    for (id, used) in uses {
        let Used::Type(tid) = used else {
            continue;
        };
        if !matches!(tid.origin(ctx.db), vlie_salsa::DeclOrigin::Bytecode)
            || !vlie_def::classpath_class_unloadable(ctx.db, from, *tid)
        {
            continue;
        }
        if let Some(at) = use_range(ctx, *id, used) {
            ctx.in_progress
                .diagnostics
                .push(Diagnostic::new(DiagnosticKind::CannotAccessClassFile, at));
        }
    }
}

/// The range a use is reported at: a member's selection, its `.` and name,
/// since javac reports the use at the `.` (ADR-0531), and otherwise the
/// expression naming the constructor or the type.
fn use_range<'db>(
    ctx: &InferenceContext<'db>,
    id: ExprId<'db>,
    used: &Used<'db>,
) -> Option<rowan::TextRange> {
    // A method reference is reported at the reference itself, where javac
    // attributes it.
    if matches!(ctx.bwsm.body.exprs[id], Expr::MethodRef { .. }) {
        let at = ctx.expr_diagnostic_range(id);
        return (!at.is_empty()).then_some(at);
    }
    let sites = ctx.java_sites();
    // A member, or a type a field access names, `java.awt.Frame`, is
    // reported at its selection.
    let selected = match used {
        // A field named by its simple name is reported at the name.
        Used::Member(..) if matches!(ctx.bwsm.body.exprs[id], Expr::Path(_)) => {
            Some(ctx.expr_diagnostic_range(id))
        }
        Used::Member(..) => Some(ctx.bwsm.source_map.member_name_in_body(&id).copied()?),
        Used::Type(_) => ctx.bwsm.source_map.member_name_in_body(&id).copied(),
        Used::Constructor(..) => None,
    };
    let at = match selected {
        Some(name) => sites.member_selection_in_body(&id).copied().unwrap_or(name),
        // A class literal's type is reported at its last name, `.Old` in
        // `p.Old.class`, where javac attributes the type.
        None => sites
            .class_literal_name_in_body(&id)
            .copied()
            .unwrap_or_else(|| ctx.expr_diagnostic_range(id)),
    };
    (!at.is_empty()).then_some(at)
}

/// The `NotInProfile` error for an expression that names a class, a static
/// qualifier `Frame.NORMAL` or a class literal's type, that `ct.sym` places
/// outside the compilation's compact `profile` (`Check.checkProfile`, which
/// `Attr.checkId` runs on every name it attributes). A type position is the
/// CST check `DeprecatedTypeUseCheck`'s concern.
fn report_not_in_profile<'db>(
    ctx: &mut InferenceContext<'db>,
    uses: &[(ExprId<'db>, Used<'db>)],
    profile: vlie_salsa::Profile,
) {
    for (id, used) in uses {
        let Used::Type(tid) = used else {
            continue;
        };
        if !ctx
            .type_decl(*tid)
            .profile(ctx.db)
            .is_some_and(|p| p > profile.value())
        {
            continue;
        }
        let Some(at) = use_range(ctx, *id, used) else {
            continue;
        };
        let class = qualified_name(ctx, *tid);
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::NotInProfile,
            at,
            [class, SmolStr::new(profile.name())],
        ));
    }
}

/// The `InternalProprietaryApiUse` warning for an expression that names a
/// class javac takes as internal proprietary API, a static qualifier
/// `Providers.getProviderList()` or a class literal's type, as
/// `Attr.checkId` runs `Check.checkSunAPI` on every type it attributes
/// (`vlie_def::is_internal_proprietary`). A type position is the CST check
/// `DeprecatedTypeUseCheck`'s concern.
fn report_proprietary<'db>(ctx: &mut InferenceContext<'db>, uses: &[(ExprId<'db>, Used<'db>)]) {
    let file = ctx.func.file(ctx.db);
    for (id, used) in uses {
        let Used::Type(tid) = used else {
            continue;
        };
        if !vlie_def::is_internal_proprietary(ctx.db, *tid, file) {
            continue;
        }
        let Some(at) = use_range(ctx, *id, used) else {
            continue;
        };
        let class = qualified_name(ctx, *tid);
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::InternalProprietaryApiUse,
            at,
            [class],
        ));
    }
}

/// The `AuxiliaryClassUse` warning for a static qualifier, `Helper.v`,
/// naming an auxiliary class another file declares. A type position is the
/// CST check `AuxiliaryClassUseCheck`'s concern.
fn report_auxiliary_qualifiers<'db>(
    ctx: &mut InferenceContext<'db>,
    uses: &[(ExprId<'db>, Used<'db>)],
) {
    for (id, used) in uses {
        let Used::Type(tid) = used else {
            continue;
        };
        let Some(file) = vlie_def::auxiliary_class_file(ctx.db, *tid) else {
            continue;
        };
        if vlie_salsa::same_declaring_file(ctx.db, file, ctx.func.file(ctx.db)) {
            continue;
        }
        let at = ctx.expr_diagnostic_range(*id);
        if at.is_empty() {
            continue;
        }
        let file_name = ctx
            .db
            .lookup_file(file)
            .and_then(|sf| sf.path(ctx.db).rsplit(['/', '\\']).next().map(SmolStr::new))
            .unwrap_or_default();
        let name = tid
            .fqn(ctx.db)
            .class_path
            .last()
            .cloned()
            .unwrap_or_default();
        ctx.in_progress.diagnostics.push(Diagnostic::with_args(
            DiagnosticKind::AuxiliaryClassUse,
            at,
            [SmolStr::new(name.as_str()), file_name],
        ));
    }
}

/// The `PreviewApiDisabled` error for a use of a preview API in a module
/// that doesn't enable preview features (with `disabled`), and the
/// `PreviewApiReflectiveUse` warning for a use of a reflective one (with
/// `reflective_on`), as javac's `Check.checkPreview` reports them.
fn report_preview_api<'db>(
    ctx: &mut InferenceContext<'db>,
    id: ExprId<'db>,
    used: &Used<'db>,
    disabled: bool,
    reflective_on: bool,
) {
    let (preview, name) = match used {
        Used::Member(owner, index, _) | Used::Constructor(owner, index) => (
            ctx.type_decl(*owner).member_preview_api(ctx.db, *index),
            qualified_name(ctx, *owner),
        ),
        Used::Type(tid) => (
            ctx.type_decl(*tid).preview_api(ctx.db),
            qualified_name(ctx, *tid),
        ),
    };
    let kind = match preview {
        vlie_def::PreviewApi::Preview if disabled => DiagnosticKind::PreviewApiDisabled,
        vlie_def::PreviewApi::Reflective if reflective_on => {
            DiagnosticKind::PreviewApiReflectiveUse
        }
        _ => return,
    };
    if let Some(at) = use_range(ctx, id, used) {
        ctx.in_progress
            .diagnostics
            .push(Diagnostic::with_args(kind, at, [name]));
    }
}

/// The `RestrictedMethodUse` warning at each call and method reference that
/// resolves to a method its class file marks restricted, as javac's
/// `Attr.checkId` asks `Check.checkRestricted` for every method it
/// attributes.
fn report_restricted<'db>(ctx: &mut InferenceContext<'db>) {
    let mut found = Vec::new();
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        let resolved = match expr {
            Expr::Call { .. } => ctx.in_progress.call_resolutions.get(id),
            Expr::MethodRef { .. } => ctx.in_progress.method_ref_resolutions.get(id),
            _ => None,
        };
        let Some((owner, index)) = resolved.copied().flatten() else {
            continue;
        };
        if !matches!(owner.origin(ctx.db), DeclOrigin::Bytecode)
            || !ctx.type_decl(owner).member_restricted(ctx.db, index)
        {
            continue;
        }
        let name = ctx
            .type_decl(owner)
            .member(ctx.db, index)
            .map(|m| SmolStr::new(m.name.as_str()))
            .unwrap_or_default();
        found.push((id, matches!(expr, Expr::MethodRef { .. }), owner, name));
    }
    for (id, is_reference, owner, name) in found {
        // javac reports a call at its member selection and a method
        // reference at the reference itself.
        let at = if is_reference {
            Some(ctx.expr_diagnostic_range(id)).filter(|r| !r.is_empty())
        } else {
            use_range(ctx, id, &Used::Member(owner, 0, SmolStr::default()))
        };
        if let Some(at) = at {
            ctx.in_progress.diagnostics.push(Diagnostic::with_args(
                DiagnosticKind::RestrictedMethodUse,
                at,
                [qualified_name(ctx, owner), name],
            ));
        }
    }
}

/// Every use in the body of a member, a constructor or a type by name.
fn uses<'db>(ctx: &InferenceContext<'db>) -> Vec<(ExprId<'db>, Used<'db>)> {
    let mut out = Vec::new();
    for (id, expr) in ctx.bwsm.body.exprs.iter() {
        // A constructor or parameterized method reference whose CST qualifier
        // is a `NAME_EXPR` / `FIELD_ACCESS_EXPR` (not a `CLASS_TYPE` visited by
        // `DeprecatedTypeUseCheck`) lowers to `receiver: None, type_ref: Some`
        // (JLS 15.13). Record its qualifier type use here alongside its
        // constructor/member use so deprecation, profile, proprietary, preview,
        // auxiliary and unreadable checks still see the referenced class.
        if let Expr::MethodRef {
            receiver: None,
            type_ref: Some(tr),
            ..
        } = expr
            && matches!(tr.unannotated(), vlie_def::TypeRef::Named { .. })
        {
            let has_cst_class_type = ctx
                .java_sites()
                .method_ref(&id)
                .is_some_and(|site| site.class_type_qualifier);
            if !has_cst_class_type {
                let resolved =
                    super::resolve::resolve_type_ref_in_body_scope(ctx, tr, ctx.expr_position(id));
                if let TypeKind::Applied { base, .. } = resolved.kind(ctx.db)
                    && reliable_index(ctx, *base)
                {
                    out.push((id, Used::Type(*base)));
                }
            }
        }
        let used = match expr {
            // An explicit constructor invocation, `super(...)` or
            // `this(...)`, uses the constructor overload selection picked.
            Expr::Call {
                receiver: None,
                method_name,
                ..
            } if method_name == "super" || method_name == "this" => ctx
                .in_progress
                .constructor_resolutions
                .get(&id)
                .copied()
                .filter(|(owner, _)| reliable_index(ctx, *owner))
                .map(|(owner, index)| Used::Constructor(owner, index)),
            Expr::Call { method_name, .. } => ctx
                .in_progress
                .call_resolutions
                .get(id)
                .copied()
                .flatten()
                .filter(|(owner, _)| reliable_index(ctx, *owner))
                .map(|(owner, index)| {
                    Used::Member(owner, index, SmolStr::from(format!("{method_name}()")))
                }),
            Expr::FieldAccess { name, .. } => {
                match ctx.in_progress.field_resolutions.get(id).copied().flatten() {
                    Some((owner, index)) => {
                        reliable_index(ctx, owner).then(|| Used::Member(owner, index, name.clone()))
                    }
                    // A qualified type named as a static qualifier,
                    // `java.awt.Frame.NORMAL` or `Outer.Inner.f()`.
                    None => static_type(ctx, id).map(Used::Type),
                }
            }
            // An anonymous class's creation selects its superclass's
            // constructor as a simple creation does (JLS 15.9.3).
            Expr::New { .. } | Expr::NewAnonymous { .. } => ctx
                .in_progress
                .constructor_resolutions
                .get(&id)
                .copied()
                .filter(|(owner, _)| reliable_index(ctx, *owner))
                .map(|(owner, index)| Used::Constructor(owner, index)),
            // The method or constructor a method reference names, which
            // javac's `Attr.visitReference` checks as it checks a call.
            Expr::MethodRef { method_name, .. } => ctx
                .in_progress
                .method_ref_resolutions
                .get(id)
                .copied()
                .flatten()
                .filter(|(owner, _)| reliable_index(ctx, *owner))
                .map(|(owner, index)| {
                    if method_name == "new" {
                        Used::Constructor(owner, index)
                    } else {
                        Used::Member(owner, index, SmolStr::from(format!("{method_name}()")))
                    }
                }),
            // The type a class literal names, `Old.class`.
            Expr::ClassLiteral(_) | Expr::ClassRef(vlie_hir::ClassRefTarget::Type(_)) => {
                class_literal_type(ctx, id).map(Used::Type)
            }
            // A type named as a static qualifier, `Old.fine()`, and a field
            // named by its simple name, its own class's or one it inherits,
            // as javac's `Attr.visitIdent` checks each through
            // `Check.checkDeprecated`.
            Expr::Path(path) => match ctx.in_progress.path_resolutions.get(id) {
                Some(ResolvedName::Type(tid)) if reliable_index(ctx, *tid) => {
                    Some(Used::Type(*tid))
                }
                Some(ResolvedName::Member {
                    owner,
                    member_index,
                }) if reliable_index(ctx, *owner) => path
                    .segments
                    .last()
                    .map(|name| Used::Member(*owner, *member_index, name.clone())),
                _ => None,
            },
            _ => None,
        };
        if let Some(used) = used {
            out.push((id, used));
        }
    }
    out
}

/// The type a field access that the walk read as a qualified type name
/// denotes, `java.awt.Frame` in `java.awt.Frame.NORMAL`.
fn static_type<'db>(ctx: &InferenceContext<'db>, id: ExprId<'db>) -> Option<TypeId<'db>> {
    // The name is what says which class: one javac can't complete types as
    // an error.
    ctx.in_progress
        .type_name(id)
        .filter(|&tid| reliable_index(ctx, tid))
}

/// The class or interface a class literal names, `Old` in `Old.class`, read
/// from the literal's type `Class<Old>`; `None` for a primitive, `void` or
/// an array.
fn class_literal_type<'db>(ctx: &InferenceContext<'db>, id: ExprId<'db>) -> Option<TypeId<'db>> {
    let InferTy::Resolved(ty) = ctx.expr_ty(id) else {
        return None;
    };
    let TypeKind::Applied { args, .. } = ty.kind(ctx.db) else {
        return None;
    };
    let [vlie_types::TypeArg::Invariant(named)] = args.as_ref() else {
        return None;
    };
    match named.kind(ctx.db) {
        TypeKind::Applied { base, .. } if reliable_index(ctx, *base) => Some(*base),
        _ => None,
    }
}

/// Whether a member index of `owner` names a real member: a local or an
/// anonymous class's resolutions record a placeholder index.
fn reliable_index(ctx: &InferenceContext<'_>, owner: TypeId<'_>) -> bool {
    matches!(
        owner.origin(ctx.db),
        DeclOrigin::Source(_) | DeclOrigin::Bytecode
    )
}

/// `owner`'s qualified name, `java.lang.Thread`.
fn qualified_name(ctx: &InferenceContext<'_>, owner: TypeId<'_>) -> SmolStr {
    let fqn = owner.fqn(ctx.db);
    let classes = fqn.class_path.join(".");
    if fqn.package.is_empty() {
        SmolStr::from(classes)
    } else {
        SmolStr::from(format!("{}.{classes}", fqn.package))
    }
}

/// Whether `owner` sits in the outermost class the body belongs to.
fn same_outermost_class(ctx: &InferenceContext<'_>, owner: TypeId<'_>) -> bool {
    let DeclOrigin::Source(file) = owner.origin(ctx.db) else {
        return false;
    };
    if !vlie_salsa::same_declaring_file(ctx.db, file, ctx.func.file(ctx.db)) {
        return false;
    }
    let Some(sf) = ctx.db.lookup_file(file) else {
        return false;
    };
    // A body in the file's own scope sits in no class.
    let Some(loc) = ctx.func.item_loc(ctx.db) else {
        return false;
    };
    let tree = ctx.declarations(sf);
    let outermost = vlie_def::compute_fqn(file, tree, &vlie_def::ItemLoc::top_level(loc.top_level));
    let fqn = owner.fqn(ctx.db);
    fqn.package == outermost.package
        && fqn
            .class_path
            .first()
            .is_some_and(|first| Some(first) == outermost.class_path.first())
}

/// Whether `annotations` carry `@Deprecated` or `@java.lang.Deprecated`.
fn has_deprecated_annotation(annotations: &[vlie_def::Annotation]) -> bool {
    annotations.iter().any(|a| {
        a.name.as_str() == "Deprecated"
            && a.qualifier
                .as_deref()
                .is_none_or(|q| q.len() == 2 && q[0].as_str() == "java" && q[1].as_str() == "lang")
    })
}

/// Whether the body belongs to a method, constructor, field or enum
/// constant that is deprecated, or is declared inside one, or to a class
/// that is or is nested in one.
fn use_site_deprecated(ctx: &InferenceContext<'_>) -> bool {
    let mut func = ctx.func;
    while let Some(step) = func.inner_step(ctx.db) {
        if let Some(member) = vlie_hir::inner_member_item(ctx.db, func) {
            let deprecated = match &member {
                vlie_def::MemberItem::Method(m) => has_deprecated_annotation(&m.annotations),
                vlie_def::MemberItem::Constructor(c) => has_deprecated_annotation(&c.annotations),
                _ => false,
            };
            if deprecated {
                return true;
            }
        }
        if let Some(field) = vlie_hir::inner_field_item(ctx.db, func)
            && has_deprecated_annotation(&field.annotations)
        {
            return true;
        }
        let parent = func.parent(ctx.db);
        if let vlie_hir::InnerClass::Local(index) = step.class {
            let parent_body = vlie_hir::function_body(ctx.db, parent);
            if let Some(tid) =
                vlie_hir::local_class_type_id(ctx.db, &parent_body.body, parent, index)
                && vlie_hir::local_class_item(ctx.db, tid)
                    .is_some_and(|item| has_deprecated_annotation(&item.annotations))
            {
                return true;
            }
        }
        func = parent;
    }
    let file = ctx.func.file(ctx.db);
    let Some(sf) = ctx.db.lookup_file(file) else {
        return false;
    };
    let tree = ctx.declarations(sf);
    let Some(loc) = ctx.func.item_loc(ctx.db) else {
        return false;
    };
    let class_at = |depth: usize| {
        let at = vlie_def::ItemLoc {
            top_level: loc.top_level,
            nesting: loc.nesting[..depth].into(),
        };
        TypeId::new(
            ctx.db,
            DeclOrigin::Source(file),
            vlie_def::compute_fqn(file, tree, &at),
        )
    };
    let innermost = class_at(loc.nesting.len());
    // The member of the item-tree class whose body this is, or whose body
    // declares the class this body belongs to: javac suppresses `deprecation`
    // inside a deprecated declaration (`Lint.augment`), its initializer's
    // and its body's anonymous classes included, so an enum constant's body
    // takes its constant's deprecation. A default constructor's body and
    // an annotation's have no member index.
    if ctx.func.member(ctx.db).is_some_and(|index| {
        ctx.type_decl(innermost).member_deprecation(ctx.db, index) != Deprecation::None
    }) {
        return true;
    }
    (0..=loc.nesting.len())
        .any(|depth| ctx.type_decl(class_at(depth)).deprecation(ctx.db) != Deprecation::None)
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;
    use vlie_salsa::TestDb;

    fn enable_deprecation(db: &mut TestDb) {
        let kind = DiagnosticKind::DeprecatedApiUse;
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
    fn deprecated_local_class_suppresses_deprecation_warning() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public @interface Deprecated { boolean forRemoval() default false; }");
        db.add_java("package p; public class Old { @Deprecated public static void legacy() {} }");
        let (sf, _) = db.add_java(
            "
            package q;
            import p.Old;

            class Use {
                void host() {
                    @Deprecated
                    class Suppressed {
                        void call() {
                            Old.legacy();
                        }
                    }
                    class Active {
                        void call() {
                            Old.legacy();
                        }
                    }
                    new Suppressed().call();
                    new Active().call();
                }
            }
            ",
        );
        enable_deprecation(&mut db);
        db.seal_workspace();
        let diags: Vec<_> = crate::type_diagnostics(db.db(), sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::DeprecatedApiUse)
            .cloned()
            .collect();
        assert_eq!(
            diags.len(),
            1,
            "expected J30002 only from non-deprecated local class: {diags:?}"
        );
    }
}
