// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether Kotlin code may write a property or an implicit parameter: a property that is readable can
//! have a setter that is not (`private set`), which an assignment, an
//! increment and a compound assignment that writes back all call. The
//! property of a Java getter has the setter the class pairs with it, or none.

use smol_str::SmolStr;
use vlie_declaration_types::{MemberDecl, MemberDeclKind};
use vlie_hir_queries::{BodyOwner, Expr, ExprId, InnerMember};
use vlie_inference_candidate_preparation::java_property_lookup::JavaPropertyOps as _;
use vlie_item_tree::{Modifiers, Visibility, queries::item_tree};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::JavaProperty;

/// How an expression writes the property it targets.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Write {
    /// `=` calls the setter alone.
    Assign,
    /// `++`, `--` and a compound assignment that writes back call the getter
    /// and then the setter.
    Update,
    /// A compound assignment whose operator isn't decided, which may write
    /// back.
    Undecided,
}

impl Write {
    /// Whether the compiler requires access to the setter for this write.
    fn needs_setter(self, ctx: &InferenceContext<'_>) -> bool {
        self == Self::Assign || ctx.kotlinc_has(vlie_core::KotlincChange::UpdateNeedsSetter)
    }
}

/// Report K04003 when the setter of the property `target` names is hidden
/// from the body being typed. A property that is itself hidden is K04002,
/// which reading its name reports. A write to the property of a Java getter
/// resolves to the setter.
pub fn check<'db>(ctx: &mut InferenceContext<'db>, target: ExprId<'db>, write: Write) {
    if vlie_inference_context::utils::is_java(ctx) {
        return;
    }
    let mut target = target;
    loop {
        target = match &ctx.bwsm.body.exprs[target] {
            Expr::Annotated { expr, .. } => *expr,
            Expr::SafeCall { call, .. } => *call,
            _ => break,
        };
    }
    // The parameter a lambda declares no list for is never assignable.
    if write != Write::Undecided
        && vlie_inference_type_lookup::implicit_parameter_context::implicit_it(ctx, target)
            .is_some()
    {
        report_read_only(ctx, target, SmolStr::new_static("it"));
        return;
    }
    if let Some(property) = ctx.java_properties.remove(&target) {
        write_java_property(ctx, target, &property, write);
        return;
    }
    if let Some(ResolvedName::ScriptProperty { file, item_index }) =
        ctx.in_progress.path_resolutions.get(target).cloned()
    {
        let prop = ctx.db.lookup_file(file).and_then(|sf| {
            match ctx.declarations(sf).items.get(item_index as usize) {
                Some(vlie_item_tree::Item::Property(p)) => Some(p.clone()),
                _ => None,
            }
        });
        if matches!(write, Write::Assign | Write::Update) {
            let api = vlie_salsa::kotlin_api_version(ctx.db, ctx.func.file(ctx.db));
            let avail =
                vlie_declaration_index::script_property_api_availability(ctx.db, file, item_index);
            if avail.available_at(api, vlie_declaration_index::KotlinApiUseSite::Read)
                && !avail.available_at(api, vlie_declaration_index::KotlinApiUseSite::Write)
            {
                let prop_name = prop
                    .as_ref()
                    .map(|p| SmolStr::new(p.name.as_str()))
                    .unwrap_or_default();
                ctx.in_progress
                    .diagnostics
                    .push(vlie_diagnostics::Diagnostic::with_args(
                        vlie_diagnostics::DiagnosticKind::KUnresolvedReference,
                        ctx.selected_name_range(target),
                        [prop_name],
                    ));
                return;
            }
        }
        let Some(prop) = prop else {
            return;
        };
        if !prop.is_var && !prop.modifiers.contains(Modifiers::LATEINIT) {
            if write != Write::Undecided {
                report_read_only(ctx, target, SmolStr::new(prop.name.as_str()));
            }
            return;
        }
        if let Some(setter) = prop.setter_visibility {
            let from = ctx.func.file(ctx.db);
            let hidden = |visibility: Visibility| {
                visibility == Visibility::Private
                    && !vlie_salsa::same_declaring_file(ctx.db, file, from)
            };
            if !hidden(prop.visibility) && hidden(setter) && write.needs_setter(ctx) {
                report_hidden_setter(
                    ctx,
                    target,
                    SmolStr::new(prop.name.as_str()),
                    setter,
                    vlie_name_resolution::declaring_file_name(ctx.db, file),
                );
            }
        }
        return;
    }
    let Some((owner, member_index)) = written_member(ctx, target) else {
        return;
    };
    if matches!(write, Write::Assign | Write::Update) {
        let from = ctx.func.file(ctx.db);
        if vlie_name_resolution::is_kotlin_member_available(
            ctx.db,
            owner,
            member_index,
            from,
            vlie_declaration_index::KotlinApiUseSite::Read,
        ) && !vlie_name_resolution::is_kotlin_member_available(
            ctx.db,
            owner,
            member_index,
            from,
            vlie_declaration_index::KotlinApiUseSite::Write,
        ) {
            let prop_name = if let Some(members) =
                vlie_hir_queries::local_or_anon_members(ctx.db, owner)
            {
                match members.get(member_index as usize) {
                    Some(vlie_item_tree::MemberItem::Property(p)) => SmolStr::new(p.name.as_str()),
                    _ => SmolStr::default(),
                }
            } else {
                ctx.type_decl(owner)
                    .member(ctx.db, member_index)
                    .map(|m| SmolStr::new(m.name.as_str()))
                    .unwrap_or_default()
            };
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::KUnresolvedReference,
                    ctx.selected_name_range(target),
                    [prop_name],
                ));
            return;
        }
    }
    if let Some(members) = vlie_hir_queries::local_or_anon_members(ctx.db, owner) {
        let (name, read_only, visibility, setter_visibility) =
            match members.get(member_index as usize) {
                Some(vlie_item_tree::MemberItem::Property(p)) => (
                    SmolStr::new(p.name.as_str()),
                    !p.is_var && !p.modifiers.contains(Modifiers::LATEINIT),
                    p.visibility,
                    p.setter_visibility,
                ),
                Some(vlie_item_tree::MemberItem::Field(f)) => (
                    SmolStr::new(f.name.as_str()),
                    f.modifiers.contains(Modifiers::FINAL),
                    f.visibility,
                    None,
                ),
                Some(vlie_item_tree::MemberItem::EnumConstant(e)) => (
                    SmolStr::new(e.name.as_str()),
                    true,
                    Visibility::Public,
                    None,
                ),
                _ => return,
            };
        if read_only && !initializes(ctx, target, owner, member_index) {
            if write != Write::Undecided {
                report_read_only(ctx, target, name);
            }
            return;
        }
        let Some(setter) = setter_visibility else {
            return;
        };
        let hidden = |v: Visibility| {
            vlie_inference_member_attribution::member_access_and_type_resolution::member_access_denied(
                ctx, owner, v,
            )
        };
        if hidden(visibility) || !hidden(setter) || !write.needs_setter(ctx) {
            return;
        }
        let declaring = owner
            .fqn(ctx.db)
            .class_path
            .last()
            .cloned()
            .unwrap_or_default();
        report_hidden_setter(ctx, target, name, setter, declaring);
        return;
    }
    let decl = ctx.type_decl(owner);
    let Some(member) = decl.member(ctx.db, member_index) else {
        return;
    };
    if is_read_only(&member) && !initializes(ctx, target, owner, member_index) {
        if write != Write::Undecided {
            report_read_only(ctx, target, SmolStr::new(member.name.as_str()));
        }
        return;
    }
    let Some(setter) = member.setter_visibility else {
        return;
    };
    let origin = owner.origin(ctx.db);
    let facade = decl.is_kotlin_file_facade(ctx.db);
    let from = ctx.func.file(ctx.db);
    let hidden = |visibility: Visibility| {
        match (visibility, &origin) {
        (Visibility::Private, DeclOrigin::Source(declared)) if facade => {
            !vlie_salsa::same_declaring_file(ctx.db, *declared, from)
        }
        _ => {
            vlie_inference_member_attribution::member_access_and_type_resolution::member_access_denied(
                ctx, owner, visibility,
            )
        }
    }
    };
    if hidden(member.visibility) || !hidden(setter) || !write.needs_setter(ctx) {
        return;
    }
    let declaring = match &origin {
        DeclOrigin::Source(declared) if facade => {
            vlie_name_resolution::declaring_file_name(ctx.db, *declared)
        }
        _ => owner
            .fqn(ctx.db)
            .class_path
            .last()
            .cloned()
            .unwrap_or_default(),
    };
    report_hidden_setter(
        ctx,
        target,
        SmolStr::new(member.name.as_str()),
        setter,
        declaring,
    );
}

/// The member the property access `target` resolved to, with the class that
/// declares it; an extension property's is the class holding it.
pub fn written_member<'db>(
    ctx: &InferenceContext<'db>,
    target: ExprId<'db>,
) -> Option<(TypeId<'db>, u32)> {
    match ctx.in_progress.field_resolutions.get(target) {
        Some(Some(member)) => Some(*member),
        _ => match ctx.in_progress.path_resolutions.get(target)? {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => Some((*owner, *member_index)),
            _ => None,
        },
    }
}

/// Whether no code but an initializer may assign `member`: a Kotlin `val`,
/// a `final` Java field or an enum constant. A `lateinit val` is its
/// declaration's own error.
pub fn is_read_only(member: &MemberDecl) -> bool {
    match member.kind {
        MemberDeclKind::Property { is_var, .. } => {
            !is_var && !member.modifiers.contains(Modifiers::LATEINIT)
        }
        MemberDeclKind::Field { .. } => member.modifiers.contains(Modifiers::FINAL),
        MemberDeclKind::EnumConstant => true,
        _ => false,
    }
}

/// Whether the read-only member `(owner, member_index)` already has a value
/// from its declaration: an initializer, a `by` delegate, or a primary
/// constructor parameter (which carries `has_initializer: true`). Matching
/// kotlinc's `checkValReassignment`, such a `val` cannot be initialized in an
/// `init` block or constructor body, whereas an uninitialized `val` is left
/// to flow analysis (including inside lambdas in `init`).
fn member_has_value<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    if let Some(members) = vlie_hir_queries::local_or_anon_members(ctx.db, owner) {
        return match members.get(member_index as usize) {
            Some(vlie_item_tree::MemberItem::Property(p)) => p.has_value(),
            Some(vlie_item_tree::MemberItem::Field(f)) => f.has_initializer,
            Some(vlie_item_tree::MemberItem::EnumConstant(_)) => true,
            _ => false,
        };
    }
    let DeclOrigin::Source(file) = owner.origin(ctx.db) else {
        return true;
    };
    let Some(sf) = ctx.db.lookup_file(file) else {
        return false;
    };
    let tree = ctx.declarations(sf);
    let Some(cls) = vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(ctx.db)) else {
        return false;
    };
    match cls.members.get(member_index as usize) {
        Some(vlie_item_tree::MemberItem::Property(p)) => p.has_value(),
        Some(vlie_item_tree::MemberItem::Field(f)) => f.has_initializer,
        Some(vlie_item_tree::MemberItem::EnumConstant(_)) => true,
        _ => false,
    }
}

/// Whether `target` names an uninitialized property of the implicit or `this`
/// receiver of the class being initialized in a body that initializes, which
/// flow analysis checks (including inside lambdas in `init`). Every body that
/// is neither a function nor an accessor may be such an initializer, provided
/// the member is not already initialized, delegated, or a constructor
/// parameter.
fn initializes<'db>(
    ctx: &InferenceContext<'db>,
    target: ExprId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> bool {
    if member_has_value(ctx, owner, member_index) {
        return false;
    }
    let initialized_class = vlie_hir_queries::inner_class_type_id(ctx.db, ctx.func).or_else(|| {
        vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id(ctx)
    });
    if initialized_class != Some(owner) {
        return false;
    }
    if let Expr::FieldAccess { receiver, .. } = &ctx.bwsm.body.exprs[target]
        && !matches!(ctx.bwsm.body.exprs[*receiver], Expr::This { .. })
    {
        return false;
    }
    let is_accessor = matches!(ctx.func.owner(ctx.db), BodyOwner::Accessor { .. })
        || ctx
            .func
            .inner_step(ctx.db)
            .is_some_and(|step| matches!(step.member, InnerMember::Accessor { .. }));
    let is_function = ctx
        .db
        .lookup_file(ctx.func.file(ctx.db))
        .is_some_and(|file| {
            let tree = item_tree(ctx.db, file);
            ctx.func.declaration(ctx.db, tree).is_some()
        });
    !is_accessor && !is_function
}

/// Report K21002 for the write `target` makes to the read-only `name`.
fn report_read_only<'db>(ctx: &mut InferenceContext<'db>, target: ExprId<'db>, name: SmolStr) {
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KValReassignment,
            ctx.selected_name_range(target),
            [name],
        ));
}

/// Resolve the write `target` makes to `property` to the setter it calls.
/// Report K21002 when the property has none, and K04003 when the body being
/// typed can access the getter and not the setter. A hidden getter is
/// K04002, which the read of the property reports.
fn write_java_property<'db>(
    ctx: &mut InferenceContext<'db>,
    target: ExprId<'db>,
    property: &JavaProperty<'db>,
    write: Write,
) {
    let Some((owner, member_index)) = property.setter(ctx, target) else {
        // A supertype that doesn't resolve may declare the setter.
        if vlie_type_hierarchy::supertypes::hierarchy_resolved(
            ctx.db,
            ctx.view,
            property.receiver(),
        ) {
            ctx.in_progress
                .diagnostics
                .push(vlie_diagnostics::Diagnostic::with_args(
                    vlie_diagnostics::DiagnosticKind::KValReassignment,
                    ctx.selected_name_range(target),
                    [property.name()],
                ));
        }
        return;
    };
    match write {
        Write::Assign => {
            ctx.in_progress
                .call_resolutions
                .insert(target, Some((owner, member_index)));
        }
        Write::Update | Write::Undecided => {
            ctx.update_setters.insert(target, (owner, member_index));
        }
    }
    if !property.is_hidden(ctx)
        && write.needs_setter(ctx)
        && vlie_inference_member_attribution::member_access_and_type_resolution::kotlin_member_denied(
            ctx,
            owner,
            member_index,
        )
        && let Some(setter) = ctx.type_decl(owner).member(ctx.db, member_index)
    {
        let declaring = owner.fqn(ctx.db).class_path.last().cloned();
        report_hidden_setter(
            ctx,
            target,
            property.name(),
            setter.visibility,
            declaring.unwrap_or_default(),
        );
    }
}

/// Report K04003 for the write `target` makes to the property `name`, whose
/// setter `declaring` declares with `visibility`.
fn report_hidden_setter<'db>(
    ctx: &mut InferenceContext<'db>,
    target: ExprId<'db>,
    name: SmolStr,
    visibility: Visibility,
    declaring: SmolStr,
) {
    let word = vlie_inference_type_attribution::member_type_projection::visibility_word(visibility);
    ctx.in_progress
        .diagnostics
        .push(vlie_diagnostics::Diagnostic::with_args(
            vlie_diagnostics::DiagnosticKind::KInvisibleSetter,
            ctx.selected_name_range(target),
            [name, SmolStr::new_static(word), declaring],
        ));
}
