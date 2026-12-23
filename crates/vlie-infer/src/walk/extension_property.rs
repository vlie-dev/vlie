// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin extension properties, `val String.half: Int get() = length / 2`,
//! read through a receiver or, by a bare name, through an implicit one. A
//! member of the receiver always wins over an extension.

use vlie_def::{Item, MemberItem};
use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_salsa::DeclOrigin;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::InferenceContext;

use super::candidate::Candidate;

/// The extension property `name` the access `expr` reads on a receiver of
/// type `receiver`, with its type there: one of the nearest scope that has a
/// property the receiver fits.
pub(super) fn on_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    receiver: Type<'db>,
) -> Option<(ResolvedName<'db>, Type<'db>)> {
    if receiver.has_error(ctx.db) {
        return None;
    }
    // The access itself reports a receiver that can be null.
    let receiver = match receiver.nullability(ctx.db) {
        Nullability::Nullable => {
            Type::new(ctx.db, receiver.kind(ctx.db).clone(), Nullability::NotNull)
        }
        _ => receiver,
    };
    let read = |name: &ResolvedName<'db>| {
        let property = Candidate::extension_property(ctx, name)?;
        super::delegate::extension_result(ctx, &property, receiver)
    };
    let found = in_scope(ctx, expr, name, &|candidate| read(candidate).is_some());
    let selected = found.into_iter().next()?;
    let ty = read(&selected)?;
    Some((selected, ty))
}

/// The property a bare `name` at `expr` reads through an implicit receiver
/// it asks before `found`, the declarations a lookup by name alone gives it,
/// with the property's type. Each receiver, innermost first, is asked for a
/// member, where it is a function literal's, and then for an extension, which
/// comes first where the body can't access the member. One
/// around the class the body belongs to is asked when nothing else has the
/// name.
pub(super) fn before<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    found: &[ResolvedName<'db>],
) -> Option<(ResolvedName<'db>, Type<'db>)> {
    let literals = super::receivers::lambda_receivers(ctx, expr);
    let extends = !in_scope(ctx, expr, name, &|_| true).is_empty();
    // A receiver that can be null gives the name only where nothing else
    // does, and the access then reports it.
    let usable = literals.iter().filter(|receiver| {
        found.is_empty() || receiver.nullability(ctx.db) != Nullability::Nullable
    });
    for receiver in usable {
        let member = || super::receivers::member_property(ctx, *receiver, name);
        let extension = || extends.then(|| on_receiver(ctx, expr, name, *receiver))?;
        let read = if extends && super::resolve::kotlin_property_hidden(ctx, *receiver, name) {
            extension().or_else(member)
        } else {
            member().or_else(extension)
        };
        if read.is_some() {
            return read;
        }
    }
    if extends
        && let Some(
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            },
        ) = found.first()
        && super::resolve::kotlin_member_denied(ctx, *owner, *member_index)
        && let Some(read) = on_implicit_receiver(ctx, expr, name)
    {
        return Some(read);
    }
    if found.is_empty() {
        let around = super::receivers::receivers_around_class(ctx);
        let read = around
            .into_iter()
            .find_map(|receiver| super::receivers::member_property(ctx, receiver, name));
        if read.is_some() {
            return read;
        }
    }
    if !extends {
        return None;
    }
    super::bare_call::receivers_before(ctx, expr, found)
        .into_iter()
        .skip(literals.len())
        .find_map(|receiver| on_receiver(ctx, expr, name, receiver))
}

/// The extension property a bare `name` at `expr` reads, with its type: one
/// for the innermost implicit receiver that fits any.
pub(super) fn on_implicit_receiver<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
) -> Option<(ResolvedName<'db>, Type<'db>)> {
    if in_scope(ctx, expr, name, &|_| true).is_empty() {
        return None;
    }
    super::receivers::implicit_receivers(ctx, expr)
        .into_iter()
        .find_map(|receiver| on_receiver(ctx, expr, name, receiver))
}

/// The implicit receiver a bare name at `expr` that reads the extension
/// property `name` passes to it, the innermost one it takes. `None` when
/// `name` is no extension property.
pub(super) fn implicit_receiver_of<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &ResolvedName<'db>,
) -> Option<Type<'db>> {
    let property = Candidate::extension_property(ctx, name)?;
    super::receivers::implicit_receivers(ctx, expr)
        .into_iter()
        .find(|receiver| super::delegate::extension_result(ctx, &property, *receiver).is_some())
}

/// The type of the access `receiver.name` at `expr` when an extension
/// property gives it one. A class name stands for its companion object, or
/// for itself when it is an object.
pub(super) fn infer_access<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    receiver_expr: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
) -> Option<InferTy<'db>> {
    if super::flow::is_java(ctx) {
        return None;
    }
    let receiver = match receiver.kind(ctx.db) {
        TypeKind::Applied { base, .. } if ctx.in_progress.is_type_name(receiver_expr) => {
            match vlie_def::companion_type_id(ctx.db, *base) {
                Some(companion) => Type::new(
                    ctx.db,
                    TypeKind::Applied {
                        base: companion,
                        args: Box::default(),
                        outer: None,
                    },
                    Nullability::NotNull,
                ),
                None if ctx.type_decl(*base).kind(ctx.db) == vlie_def::DeclKind::Object => receiver,
                None => return None,
            }
        }
        _ => receiver,
    };
    let (property, ty) = on_receiver(ctx, expr, name, receiver)?;
    if let ResolvedName::Member {
        owner,
        member_index,
    }
    | ResolvedName::Extension {
        receiver: owner,
        member_index,
    } = property
    {
        ctx.in_progress
            .field_resolutions
            .insert(expr, Some((owner, member_index)));
    }
    Some(InferTy::Resolved(ty))
}

/// The extension properties `name` of the nearest scope around `expr` with
/// one `accepts` takes.
fn in_scope<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
    name: &str,
    accepts: &dyn Fn(&ResolvedName<'db>) -> bool,
) -> smallvec::SmallVec<[ResolvedName<'db>; 1]> {
    vlie_resolve::resolve_extension_property_in_body(
        ctx.db,
        &vlie_resolve::UseSite {
            imports: ctx.fim(),
            func: ctx.func,
            body: &ctx.bwsm,
            scope: super::resolve::path_scope(ctx, expr),
        },
        name,
        &crate::InferredSupertypes,
        accepts,
    )
}

/// The source declaration of a property that is member `index` of `owner`,
/// or of its file when `owner` is the file's facade, with where it is.
pub(super) fn source_property<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    owner: vlie_salsa::TypeId<'db>,
    index: u32,
) -> Option<(
    vlie_salsa::SourceFile,
    vlie_def::ItemLoc,
    u32,
    &'a vlie_def::PropertyItem,
)> {
    let DeclOrigin::Source(file) = owner.origin(ctx.db) else {
        return None;
    };
    let file = ctx.db.lookup_file(file)?;
    let tree = ctx.declarations(file);
    if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) {
        let Item::Property(property) = tree.items.get(index as usize)? else {
            return None;
        };
        return Some((file, vlie_def::ItemLoc::top_level(index), 0, property));
    }
    let loc = vlie_def::locate_class_path(tree, &owner.fqn(ctx.db).class_path)?;
    let MemberItem::Property(property) = vlie_def::class_member(tree, &loc, index)? else {
        return None;
    };
    Some((file, loc, index, property))
}
