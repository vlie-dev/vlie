// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a write outside the plain flow of a body can break the smart cast
//! that a read of its local needs.

use rowan::TextSize;
use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use vlie_hir_queries::{BindingId, ExprId, FunctionLoc, ScopeIdx};
use vlie_type_model::Type;
use vlie_type_relations::SubtypeChecker;

use super::{
    AnonymousObject, CandidateWrite, CapturedLocals, EnclosingFunction, Fork, Lambda,
    MemberPlacement, Position, Stored, lambdas_within, stepped_target,
};
use crate::context::InferenceContext;

/// Whether a local that holds a value of type `stored` still has the type
/// `narrowed`, as kotlinc's `allAssignmentsPreserveType` decides.
fn preserves<'db>(ctx: &InferenceContext<'db>, stored: Type<'db>, narrowed: Type<'db>) -> bool {
    // A resolved error type already has its own diagnostic.
    if stored.has_error(ctx.db) {
        return true;
    }
    let mut owners = FxHashSet::default();
    for ty in [stored, narrowed] {
        vlie_type_views::type_keys::collect_type_variable_owners(ctx.db, ty, &mut owners);
    }
    SubtypeChecker::with_distinct_rigid(ctx.db, ctx.view, owners)
        .with_flexible_platform()
        .is_subtype(stored, narrowed)
}

/// A smart-cast read of a local, as
/// [`InferenceContext::local_read_unstable`] judges it.
#[derive(Copy, Clone, Debug)]
pub struct LocalRead<'db> {
    /// The body and expression that consume the narrowing.
    pub body: FunctionLoc<'db>,
    pub expr: ExprId<'db>,
    /// The scope the read sits in.
    pub scope: ScopeIdx<'db>,
    /// Where the read starts in `body`.
    pub at: TextSize,
    /// The narrowed type the read needs, or no type for an aliasing read
    /// that requires stable variable identity.
    pub narrowed: Option<Type<'db>>,
}

/// What is around a read, inside the scope of its local.
struct ReadPlace<'db> {
    /// The lambdas and local functions, the nearest first.
    lambdas: SmallVec<[Lambda<'db>; 2]>,
    function: Option<EnclosingFunction<'db>>,
    /// The anonymous objects with the read in a member or in a supertype
    /// argument.
    objects: SmallVec<[AnonymousObject<'db>; 1]>,
    /// Whether the read is in a supertype argument of one of them.
    constructs: bool,
}

impl<'db> CapturedLocals<'db> {
    /// Whether a smart cast on `binding` at `read` is unstable, because a
    /// write that can break the narrowing
    ///
    /// - runs in a closure that doesn't run in place and starts before the
    ///   read;
    /// - can follow the creation of a closure around the read that doesn't
    ///   run in place, as the constructor of an anonymous object doesn't;
    /// - is in a lambda argument of a call around the function that reads,
    ///   since the call can run its arguments in any order; or
    /// - is in any part of an anonymous object around the read.
    ///
    /// `runs_in_place` judges the lambdas of the body that holds the read,
    /// which `ctx` infers. The completed classification judges those of any
    /// other body.
    pub(crate) fn is_unstable(
        &self,
        binding: BindingId<'db>,
        ctx: &InferenceContext<'db>,
        read: &LocalRead<'db>,
        runs_in_place: impl Fn(ExprId<'db>) -> bool,
    ) -> bool {
        let Some(local) = self.locals.get(&binding) else {
            return false;
        };
        let in_place = |lambda: Lambda<'db>| {
            if lambda.0 == read.body {
                runs_in_place(lambda.1)
            } else {
                self.in_place.contains(&lambda)
            }
        };
        let member = self.members.get(&read.body);
        let around = self.around_read(ctx, local.declared_in, member, read);
        // Whether a member body runs later than the class is declared, or in
        // a function that can.
        let defers = |member: &MemberPlacement<'db>| {
            member.deferred
                || member.unrecorded
                || around.constructs
                || around
                    .lambdas
                    .iter()
                    .any(|&lambda| Some(lambda.0) != self.owner && !in_place(lambda))
        };
        let class = member
            .filter(|&member| defers(member))
            .map(|member| member.class);
        let follows = |fork: Fork<'db>| match fork {
            Fork::Class(declared) => {
                class == Some(declared)
                    || (member.is_none() && around.objects.contains(&(read.body, declared)))
            }
            Fork::Lambda(expr) => around.lambdas.iter().any(|&lambda| {
                Some(lambda.0) == self.owner && lambda.1 == expr && !in_place(lambda)
            }),
        };
        let offset = member.map_or_else(TextSize::default, |member| member.offset);
        let read_at = self.position(read.at + offset);
        local.writes.iter().any(|write| {
            (write
                .closure
                .entered(&in_place)
                .is_some_and(|entered_at| self.position(entered_at) < read_at)
                || write.follows.iter().copied().any(&follows)
                || (around.function).is_some_and(|function| self.races(write, function))
                || write
                    .objects
                    .iter()
                    .any(|object| around.objects.contains(object)))
                && self.breaks(ctx, write, read, &read_at)
        })
    }

    /// What is around `read` inside `declared_in`, the scope of the declaring
    /// body that declares the local.
    fn around_read(
        &self,
        ctx: &InferenceContext<'db>,
        declared_in: ScopeIdx<'db>,
        member: Option<&MemberPlacement<'db>>,
        read: &LocalRead<'db>,
    ) -> ReadPlace<'db> {
        let own = &ctx.bwsm.scopes;
        let (Some(owner), Some(member)) = (self.owner, member) else {
            let sites = self.lambdas_in(read.body, lambdas_within(own, declared_in, read.scope));
            let creations: SmallVec<[_; 1]> = self
                .creations_around(read.body, read.at)
                .filter(|creation| own.encloses(declared_in, creation.scope))
                .collect();
            return ReadPlace {
                lambdas: sites.iter().map(|site| site.lambda).collect(),
                function: EnclosingFunction::nearest(&sites, creations.iter().copied()),
                objects: creations
                    .iter()
                    .map(|creation| (read.body, creation.class))
                    .collect(),
                constructs: !creations.is_empty(),
            };
        };
        let inner = self.lambdas_in(read.body, own.lambda_scopes(read.scope));
        let constructed: SmallVec<[_; 1]> = self
            .creations_around(read.body, read.at + member.offset)
            .collect();
        let declaring = vlie_hir_queries::function_body(ctx.db, owner);
        let outer = self.lambdas_in(
            owner,
            lambdas_within(&declaring.scopes, declared_in, member.scope),
        );
        let constructing: SmallVec<[_; 1]> = self
            .creations_around(owner, member.class_range.start())
            .filter(|creation| declaring.scopes.encloses(declared_in, creation.scope))
            .collect();
        ReadPlace {
            lambdas: (inner.iter().map(|site| site.lambda))
                .chain(member.lambdas.iter().copied())
                .chain(outer.iter().map(|site| site.lambda))
                .collect(),
            function: EnclosingFunction::nearest(&inner, constructed.iter().copied())
                .or(member.function)
                .or_else(|| EnclosingFunction::nearest(&outer, constructing.iter().copied())),
            objects: (constructed.iter())
                .map(|creation| (read.body, creation.class))
                .chain(member.objects.iter().copied())
                .chain(constructing.iter().map(|creation| (owner, creation.class)))
                .collect(),
            constructs: !constructed.is_empty() || !constructing.is_empty(),
        }
    }

    /// Whether `write` is in a lambda argument of a call whose operands hold
    /// `function`, a different function. kotlinc enters a function with the
    /// assignments of every other lambda argument of the calls in progress
    /// (`capturedByMultipleLambdas.kt` of its diagnostic tests).
    fn races(&self, write: &CandidateWrite<'db>, function: EnclosingFunction<'db>) -> bool {
        write.closure.lambdas.iter().any(|&(writing, _)| {
            function.lambda != Some(writing)
                && self
                    .operands
                    .get(&writing)
                    .is_some_and(|operands| operands.contains(function.start))
        })
    }

    /// Whether `write` can break the narrowing that `read` needs: it changes
    /// the identity an aliasing read depends on, its value has no type at the
    /// read, or the type of its value is no subtype of the narrowed one.
    fn breaks(
        &self,
        ctx: &InferenceContext<'db>,
        write: &CandidateWrite<'db>,
        read: &LocalRead<'db>,
        read_at: &Position,
    ) -> bool {
        let Some(narrowed) = read.narrowed else {
            return true;
        };
        let (body, expr) = write.site;
        let current = (body == read.body && self.owner != Some(body))
            .then(|| ctx.enclosing_write_values.get(&expr))
            .flatten();
        let stored = match current {
            Some(ty) => ty.map_or(Stored::Unknown, Stored::Value),
            None => self
                .stored
                .get(&write.site)
                .copied()
                .unwrap_or(Stored::Unknown),
        };
        match stored {
            Stored::Deferred => false,
            Stored::Unknown => true,
            // K2 resolves lambda arguments after ordinary arguments. The
            // ordering is also shared by member reads, so a later member's
            // write is unknown at an earlier member even when its type has
            // already been collected by the inference pass. An increment or a
            // decrement alone reads its operand with its own value known.
            Stored::Value(ty) => {
                let own_operand = body == read.body
                    && (expr == read.expr
                        || stepped_target(&ctx.bwsm.body.exprs[expr]) == Some(read.expr));
                !(own_operand || self.position(write.available_at) < *read_at)
                    || !preserves(ctx, ty, narrowed)
            }
        }
    }
}
