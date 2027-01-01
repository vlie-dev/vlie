// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Receiver reachability.

use crate::candidate_constraints::SiteOps as _;

use vlie_hir_queries::ExprId;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::TypeId;
use vlie_type_model::{Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_context::state::Site;

use vlie_inference_receiver_lookup::receiver_scope::generic_owner;
use vlie_inference_receiver_lookup::receiver_scope::implicit_receivers;
/// An extension binds bare `this` and `this@name` to its receiver, in its
/// body or, for a property, in its accessors'. In a member of a class the
/// extension's body declares, only the label reaches the receiver.
use vlie_inference_receiver_lookup::receiver_scope::member_classes;

/// A declaration that a lookup of a Kotlin call's name found, with how the
/// call reaches it. A member extension of a generic class takes that class's
/// type arguments from its dispatch receiver, so one declaration is another
/// candidate through each implicit receiver that has it for a member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reached<'db> {
    pub name: ResolvedName<'db>,
    /// The dispatch receiver, for a member extension of a generic class.
    pub dispatch: Option<Type<'db>>,
}

impl<'db> std::ops::Deref for Reached<'db> {
    type Target = ResolvedName<'db>;

    fn deref(&self) -> &ResolvedName<'db> {
        &self.name
    }
}

impl<'db> Reached<'db> {
    /// `name` as it is declared.
    pub fn declared(name: ResolvedName<'db>) -> Self {
        Self {
            name,
            dispatch: None,
        }
    }

    /// The last sighting of a declaration in unsuccessful tower resolution.
    /// K2's override filtering replaces an earlier occurrence of the same
    /// declaration with the later one even when their dispatch types differ.
    pub fn refused(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        name: &ResolvedName<'db>,
    ) -> Self {
        Self::each(ctx, expr, name)
            .pop()
            .unwrap_or_else(|| Self::declared(name.clone()))
    }

    /// The member extension `name` through the dispatch receiver `dispatch`.
    pub fn through(
        ctx: &InferenceContext<'db>,
        name: ResolvedName<'db>,
        dispatch: Type<'db>,
    ) -> Self {
        let dispatch = generic_owner(ctx, &name).map(|_| dispatch);
        Self { name, dispatch }
    }

    /// `name` through each implicit receiver at `expr` that can dispatch it,
    /// innermost first, reusing cached receiver-to-owner sets when provided.
    fn each_with(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        implicits: &mut Option<Vec<(Type<'db>, rustc_hash::FxHashSet<TypeId<'db>>)>>,
        name: &ResolvedName<'db>,
    ) -> smallvec::SmallVec<[Self; 1]> {
        let owner = generic_owner(ctx, name).filter(|_| {
            vlie_inference_type_attribution::invocation_types::is_extension_function(ctx, name)
        });
        let mut each: smallvec::SmallVec<[Self; 1]> = smallvec::SmallVec::new();
        if let Some(owner) = owner {
            let receivers = implicits.get_or_insert_with(|| {
                implicit_receivers(ctx, expr)
                    .into_iter()
                    .map(|receiver| {
                        let mut owners = rustc_hash::FxHashSet::default();
                        for class in member_classes(ctx, receiver) {
                            if let TypeKind::Applied { base, .. } = class.kind(ctx.db) {
                                owners.insert(*base);
                            }
                            for sup in vlie_type_hierarchy::supertypes::parameterized_supertypes(
                                ctx.db, ctx.view, class,
                            )
                            .iter()
                            {
                                if let TypeKind::Applied { base, .. } = sup.kind(ctx.db) {
                                    owners.insert(*base);
                                }
                            }
                        }
                        (receiver, owners)
                    })
                    .collect()
            });
            for (receiver, owners) in receivers.iter() {
                if owners.contains(&owner) {
                    each.push(Self {
                        name: name.clone(),
                        dispatch: Some(*receiver),
                    });
                }
            }
        }
        if each.is_empty() {
            each.push(Self::declared(name.clone()));
        }
        each
    }

    /// `name` through each implicit receiver at `expr` that can dispatch it,
    /// innermost first. Never empty: a declaration that needs no dispatch
    /// receiver's type arguments is there once.
    fn each(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        name: &ResolvedName<'db>,
    ) -> smallvec::SmallVec<[Self; 1]> {
        let mut implicits = None;
        Self::each_with(ctx, expr, &mut implicits, name)
    }

    /// `name` as the call that found `reached` reaches it.
    pub fn among(reached: &[Self], name: &ResolvedName<'db>) -> Self {
        let found = reached.iter().find(|found| found.name == *name);
        found.map_or_else(|| Self::declared(name.clone()), Self::clone)
    }

    /// `name` through the innermost implicit receiver at `expr` with which
    /// `accepts` takes it.
    pub fn find(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        name: &ResolvedName<'db>,
        accepts: &dyn Fn(&Self) -> bool,
    ) -> Option<Self> {
        Self::each(ctx, expr, name).into_iter().find(accepts)
    }

    /// The declarations `names`, which a lookup found for `accepts`, each
    /// through the receiver with which it takes it.
    pub fn all(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        names: impl IntoIterator<Item = ResolvedName<'db>>,
        accepts: &dyn Fn(&Self) -> bool,
    ) -> smallvec::SmallVec<[Self; 1]> {
        let mut implicits = None;
        names
            .into_iter()
            .map(|name| {
                let mut each = Self::each_with(ctx, expr, &mut implicits, &name);
                let taken = match each.len() {
                    1 => 0,
                    _ => each.iter().position(accepts).unwrap_or_default(),
                };
                each.swap_remove(taken)
            })
            .collect()
    }

    /// The extension `name` as a call at `expr` on a value of type `receiver`
    /// reaches it: through the innermost implicit receiver with which it takes
    /// that value, or the innermost of all when it takes it with none.
    pub fn on_value(
        ctx: &InferenceContext<'db>,
        expr: ExprId<'db>,
        name: &ResolvedName<'db>,
        receiver: Type<'db>,
    ) -> Self {
        let mut each = Self::each(ctx, expr, name);
        let taken = each
            .iter()
            .position(|name| {
                crate::receiver_applicability::takes_receiver(ctx, name, Some(receiver))
            })
            .unwrap_or_default();
        each.swap_remove(taken)
    }

    /// Where the call reaches the declaration's class's type arguments from.
    pub fn site(&self, ctx: &InferenceContext<'db>) -> Site<'db> {
        match (self.dispatch, generic_owner(ctx, &self.name)) {
            (Some(dispatch), Some(owner)) => Site::dispatched(ctx, dispatch, owner),
            _ => Site::Declared,
        }
    }

    /// The dispatch receiver type, when this candidate is reached through one.
    pub fn dispatch_type(&self) -> Option<Type<'db>> {
        self.dispatch
    }

    /// Whether the declaration is reached through a dispatch receiver whose
    /// type arguments it takes.
    pub fn is_dispatched(&self) -> bool {
        self.dispatch.is_some()
    }
}
