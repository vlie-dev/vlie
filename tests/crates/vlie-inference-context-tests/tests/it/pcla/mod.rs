// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The constraint storage of postponed bodies: which variables it knows, what
//! it gives a candidate's own system and what it takes back.

mod components;
mod exchange;
mod identity;
mod merge;
mod occurrences;
mod receivers;
mod storage;
mod trial_properties;
mod trials;

use vlie_declaration_index::resolve_type_id_from;
use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_constraints::{Bound, BoundSource};
use vlie_inference_context::InferenceContext;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_type_model::{InferVarFlavour, InferVarId, Nullability, Type, TypeArg, TypeKind};

use crate::support::{call_of, context, kotlin};

/// Two calls in the callback of `outer`, one beside it, and the body of
/// another function that stands for a class member's.
const SOURCE: &str = "fun f() {
    outer({ first(one); second() }, two)
    sibling()
}
fun g() { member(three) }
open class Base
class Left : Base()
class Right : Base()
class Box<T>";

/// Runs `check` on the fresh context of the body of `f` in [`SOURCE`].
fn in_body(check: impl for<'db> FnOnce(&mut InferenceContext<'db>)) {
    let (db, file) = kotlin(SOURCE);
    check(&mut context(db.db(), file, 0));
}

/// The class type `name` of [`SOURCE`].
fn class<'db>(ctx: &InferenceContext<'db>, name: &str) -> Type<'db> {
    applied(ctx, name, Box::new([]))
}

fn applied<'db>(ctx: &InferenceContext<'db>, name: &str, args: Box<[TypeArg<'db>]>) -> Type<'db> {
    let base = resolve_type_id_from(ctx.db, ctx.file, "", name).expect("a class of the file");
    let outer = None;
    not_null(ctx, TypeKind::Applied { base, args, outer })
}

/// `Box<argument>`.
fn boxed<'db>(ctx: &InferenceContext<'db>, argument: Type<'db>) -> Type<'db> {
    applied(ctx, "Box", Box::new([TypeArg::Invariant(argument)]))
}

/// A class type whose class no file declares.
fn unresolved<'db>(ctx: &InferenceContext<'db>) -> Type<'db> {
    let name = FqName::from_segments("demo", &["Missing"]);
    let kind = TypeKind::Applied {
        base: TypeId::new(ctx.db, DeclOrigin::Error, name),
        args: Box::new([]),
        outer: None,
    };
    not_null(ctx, kind)
}

fn not_null<'db>(ctx: &InferenceContext<'db>, kind: TypeKind<'db>) -> Type<'db> {
    Type::new(ctx.db, kind, Nullability::NotNull)
}

/// The type `α` of the body variable `id`.
fn open<'db>(ctx: &InferenceContext<'db>, id: InferVarId) -> Type<'db> {
    let flavour = InferVarFlavour::BuilderReceiver;
    not_null(ctx, TypeKind::InferVar { id, flavour })
}

/// The type `α` of `id`, a variable of a candidate's own system.
fn local<'db>(ctx: &InferenceContext<'db>, id: InferVarId) -> Type<'db> {
    let flavour = InferVarFlavour::Invocation;
    not_null(ctx, TypeKind::InferVar { id, flavour })
}

/// `ty` with the platform nullability, `T!`.
fn platform<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    ty.with_top_nullability(ctx.db, Nullability::Unknown)
}

/// The variable of the first type parameter of the body's call of `name`.
fn variable(ctx: &InferenceContext<'_>, name: &str) -> InferVarId {
    ctx.pcla.variable(call_of(ctx, name), 0)
}

/// The argument at `index` of the body's call of `name`.
fn argument<'db>(ctx: &InferenceContext<'db>, name: &str, index: usize) -> ExprId<'db> {
    match &ctx.bwsm.body.exprs[call_of(ctx, name)] {
        Expr::Call { args, .. } => args[index],
        _ => panic!("a call of {name}"),
    }
}

/// Records `bound` of `id` as the body's call of `first` contributes it.
fn record<'db>(ctx: &mut InferenceContext<'db>, id: InferVarId, bound: Bound<'db>) {
    let first = call_of(ctx, "first");
    assert!(ctx.pcla.record(ctx.db, id, bound, first));
}

fn lower(ty: Type<'_>) -> Bound<'_> {
    Bound::lower(ty, BoundSource::Receiver)
}

fn upper(ty: Type<'_>) -> Bound<'_> {
    Bound::upper(ty, BoundSource::Receiver)
}

fn equal(ty: Type<'_>) -> Bound<'_> {
    Bound::equal(ty, BoundSource::Receiver)
}

/// The type the body reads at an occurrence of `id` with what is fixed so far.
fn fixed<'db>(ctx: &InferenceContext<'db>, id: InferVarId) -> Option<Type<'db>> {
    let occurrence = open(ctx, id);
    let read = ctx.pcla.substitute_fixed(ctx.db, occurrence);
    (read != occurrence).then_some(read)
}
