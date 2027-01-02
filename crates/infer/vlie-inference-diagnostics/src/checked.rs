// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checked-exception flow analysis: `UnreportedCheckedException` (J23001) and
//! `ExceptionNeverThrownInTry` (J23003).
//!
//! Runs as a post-pass over the typed body inside `inference`, where call
//! resolutions still carry real `TypeId`s. It walks the HIR structurally with a
//! stack of active `catch` handlers:
//!
//! - **J23001** — a checked exception raised by a `throw` of a checked type, or a
//!   call to a method whose declared `throws` set contains a checked type, that
//!   is neither covered by an enclosing handler nor listed in the enclosing
//!   method's own `throws` clause.
//! - **J23003** — a single-type `catch` of a checked exception the try body
//!   provably cannot throw, computed only when the body's thrown set is *fully
//!   known* (no unresolved callee, no `new`).
//!
//! Soundness rules that keep it free of false positives:
//! - A callee whose thrown types can't be read (unresolved, or a `throws`
//!   naming a type variable) contributes nothing to the escaping set (J23001
//!   misses rather than mis-fires) and marks a try body's thrown set *not fully
//!   known* (suppressing J23003). A classpath callee's thrown types come from
//!   its class file (REQ-9772).
//! - The analysis is skipped entirely when `java.lang.Throwable` is unresolvable
//!   (no hierarchy ⇒ no classification). Lambda bodies use their own function
//!   type's throws clause, independent of the enclosing body's handlers.
//! - A `new T(..)` contributes its constructor's declared checked `throws` when
//!   the constructor is unambiguous (a source class with no explicit constructor,
//!   or exactly one declared constructor, a class file's included); an
//!   overloaded constructor, and any anonymous-class `new C(){..}`, still only
//!   marks the thrown set *not fully known*. A try-with-resources' implicit `close()` throws (lowered into
//!   the synthesized `finally`) are counted toward the try's thrown set for
//!   J23003.

mod argument;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{BindingId, CatchClause, Expr, ExprId, HirNode, each_child};
use vlie_item_tree::{MemberItem, TypeRef};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use vlie_inference_context::context::{
    InferenceContext, resolve_type_ref_impl, resolve_type_ref_with_owner,
};
use vlie_type_relations::SubtypeChecker;

pub use argument::argument_exceptions;

/// The JDK hierarchy anchors + a reusable subtype checker.
struct Anchors<'db> {
    throwable: TypeId<'db>,
    runtime: Option<TypeId<'db>>,
    error: Option<TypeId<'db>>,
    checker: SubtypeChecker<'db>,
}

impl<'db> Anchors<'db> {
    fn resolve(ctx: &InferenceContext<'db>) -> Option<Self> {
        let throwable = resolve_fqn(ctx, "Throwable")?;
        Some(Self {
            throwable,
            runtime: resolve_fqn(ctx, "RuntimeException"),
            error: resolve_fqn(ctx, "Error"),
            checker: SubtypeChecker::new(ctx.db, ctx.view),
        })
    }

    fn subtype(&mut self, db: &'db dyn vlie_salsa::Db, sub: TypeId<'db>, sup: TypeId<'db>) -> bool {
        if sub == sup {
            return true;
        }
        let mk = |t: TypeId<'db>| {
            Type::new(
                db,
                TypeKind::Applied {
                    base: t,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            )
        };
        self.checker.is_subtype(mk(sub), mk(sup))
    }

    /// Whether `tid` is a checked exception (subtype of `Throwable`, not of
    /// `RuntimeException`/`Error`).
    fn is_checked(&mut self, db: &'db dyn vlie_salsa::Db, tid: TypeId<'db>) -> bool {
        if !self.subtype(db, tid, self.throwable) {
            return false;
        }
        let unchecked = self.runtime.is_some_and(|rt| self.subtype(db, tid, rt))
            || self.error.is_some_and(|er| self.subtype(db, tid, er));
        !unchecked
    }
}

fn resolve_fqn<'db>(ctx: &InferenceContext<'db>, name: &str) -> Option<TypeId<'db>> {
    let tr = TypeRef::named(
        [
            vlie_item_tree::Name::new("java"),
            vlie_item_tree::Name::new("lang"),
        ],
        vlie_item_tree::Name::new(name),
    );
    let ty = resolve_type_ref_impl(ctx.db, ctx.fim(), &tr);
    base_tid(ctx.db, ty)
}

fn base_tid<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> Option<TypeId<'db>> {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
}

fn simple_name<'db>(ctx: &InferenceContext<'db>, tid: TypeId<'db>) -> SmolStr {
    tid.fqn(ctx.db)
        .class_path
        .last()
        .map(|s| SmolStr::new(s.as_str()))
        .unwrap_or_default()
}

/// A method's declared checked-`throws` set, or `Unknown` when it cannot be read
/// (bytecode owner, unresolved member).
enum Throws<'db> {
    Known(Vec<TypeId<'db>>),
    Unknown,
}

/// The (all, not only checked) thrown `TypeId`s of the method or constructor
/// at `(owner, member_index)`. For an invocation `call`, these are its
/// invocation type's thrown types (JLS 15.12.2.6): a type variable of the
/// method takes the type inference solved for it, and one of its class the
/// argument the invocation's receiver gives it, the member read as a member of
/// that type (javac's `Types.memberType`), so `close()` on a
/// `Res<InterruptedException>` throws `InterruptedException`. A type
/// variable left without a class, as in a declaration read with no call,
/// makes the set `Unknown`, so J23003 never calls a caught `IOException`
/// never thrown. An invocation of an abstract method throws only what every
/// abstract method of the same signature its receiver's type has allows, as
/// [`override_equivalent_throws`] reads it.
fn method_throws<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    call: Option<ExprId<'db>>,
) -> Throws<'db> {
    let declared = declared_method_throws(ctx, owner, member_index, call);
    match call {
        Some(call) => override_equivalent_throws(ctx, call, owner, member_index, declared),
        None => declared,
    }
}

/// What the invocation `call` of the abstract method `(owner, member_index)`,
/// which throws `chosen`, throws when its receiver's type has other abstract
/// methods of the same name whose signatures are override-equivalent to it,
/// all of them maximally specific (JLS 15.12.2.5): each type one of them
/// throws that every one's `throws` allows, a subtype of one of its types. So
/// `t.test()` for `<T extends A & B>`, with `A`'s `test() throws Exception`
/// and `B`'s `test()`, throws nothing, and with an `Io`'s `test() throws
/// IOException` in place of `B`'s, throws `IOException`. `Unknown` when
/// another's `throws` can't be read.
fn override_equivalent_throws<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    chosen: Throws<'db>,
) -> Throws<'db> {
    let db = ctx.db;
    let Throws::Known(chosen) = chosen else {
        return Throws::Unknown;
    };
    let Expr::Call {
        receiver: Some(receiver),
        method_name,
        ..
    } = &ctx.bwsm.body.exprs[call]
    else {
        return Throws::Known(chosen);
    };
    let picked = vlie_name_resolution::ResolvedName::Member {
        owner,
        member_index,
    };
    if chosen.is_empty()
        || !vlie_inference_receiver_lookup::overload_inputs::is_abstract_member(ctx, &picked)
    {
        return Throws::Known(chosen);
    }
    let Some(InferTy::Resolved(receiver_ty)) = ctx.in_progress.expr_tys.get(*receiver) else {
        return Throws::Known(chosen);
    };
    let classes: Vec<TypeId<'db>> = match receiver_ty.kind(db) {
        TypeKind::TypeParam { owner, index } => {
            vlie_inference_receiver_lookup::call_site::type_param_member_bounds(ctx, *owner, *index)
        }
        _ => vlie_type_hierarchy::declared_bounds::applied_bound_parts_in_view(
            db,
            ctx.view,
            *receiver_ty,
        ),
    }
    .into_iter()
    .filter_map(|t| base_tid(db, t))
    .collect();
    let erased = |class: TypeId<'db>, o: TypeId<'db>, i: u32| {
        vlie_type_relations::member_parameters::erased_parameter_names(db, ctx.view, class, o, i)
    };
    let Some(signature) = classes.iter().find_map(|&c| erased(c, owner, member_index)) else {
        return Throws::Known(chosen);
    };
    let mut others: Vec<(TypeId<'db>, u32)> = Vec::new();
    for &class in &classes {
        for found in vlie_name_resolution::members_over_type_closure(
            db,
            class,
            method_name,
            ctx.func.file(db),
        ) {
            let vlie_name_resolution::ResolvedName::Member {
                owner: o,
                member_index: i,
            } = found
            else {
                continue;
            };
            if (o, i) != (owner, member_index)
                && !others.contains(&(o, i))
                && vlie_inference_receiver_lookup::overload_inputs::is_abstract_member(ctx, &found)
                && erased(class, o, i).as_ref() == Some(&signature)
            {
                others.push((o, i));
            }
        }
    }
    if others.is_empty() {
        return Throws::Known(chosen);
    }
    let mut clauses = vec![chosen];
    for (o, i) in others {
        let Throws::Known(allowed) = declared_method_throws(ctx, o, i, Some(call)) else {
            return Throws::Unknown;
        };
        clauses.push(allowed);
    }
    let mut checker = SubtypeChecker::new(db, ctx.view);
    let mut kept: Vec<TypeId<'db>> = Vec::new();
    for &t in clauses.iter().flatten() {
        if !kept.contains(&t)
            && clauses.iter().all(|clause| {
                clause
                    .iter()
                    .any(|&a| checker.is_subtype(applied(db, t), applied(db, a)))
            })
        {
            kept.push(t);
        }
    }
    Throws::Known(kept)
}

/// The thrown types the `throws` clause of `(owner, member_index)` declares,
/// read for the invocation `call` as [`method_throws`] describes.
fn declared_method_throws<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    call: Option<ExprId<'db>>,
) -> Throws<'db> {
    let db = ctx.db;
    // A `throws` clause's simple names resolve against its declaring file's
    // imports, not the caller's: Mockito's own unchecked
    // `org.mockito.creation.instance.InstantiationException` is no
    // `java.lang.InstantiationException`, whatever the caller's file
    // happens to have in scope.
    let (throws, method_params, declaring_fim): (
        Vec<TypeRef>,
        Vec<SmolStr>,
        Option<std::sync::Arc<vlie_name_resolution::FileImportMap<'db>>>,
    ) = match owner.origin(db) {
        DeclOrigin::Source(file) => {
            let Some(sf) = db.lookup_file(file) else {
                return Throws::Unknown;
            };
            let tree = ctx.declarations(sf);
            let fqn = owner.fqn(db);
            let Some(cls) = vlie_declaration_index::locate_class_path(tree, &fqn.class_path)
                .and_then(|loc| vlie_declaration_index::navigate_class_item(tree, &loc))
            else {
                return Throws::Unknown;
            };
            let member = cls.members.get(member_index as usize);
            let (throws, params) = match member {
                Some(MemberItem::Method(m)) => (&m.throws, &m.type_params),
                Some(MemberItem::Constructor(c)) => (&c.throws, &c.type_params),
                _ => return Throws::Unknown,
            };
            (
                throws.to_vec(),
                params
                    .iter()
                    .map(|tp| SmolStr::new(tp.name.as_str()))
                    .collect(),
                Some(vlie_name_resolution::file_import_map(db, sf)),
            )
        }
        DeclOrigin::Bytecode => {
            let decl = ctx.type_decl(owner);
            let Some(throws) = decl.member_throws(db, member_index) else {
                return Throws::Unknown;
            };
            let params = decl
                .member_generic_signature(db, member_index)
                .map(|params| {
                    params
                        .iter()
                        .map(|tp| SmolStr::new(tp.name.as_str()))
                        .collect()
                })
                .unwrap_or_default();
            // A class file names every class by its binary name, so the
            // caller's import map resolves it as well as any.
            (throws.to_vec(), params, None)
        }
        _ => return Throws::Unknown,
    };
    let fim = declaring_fim.as_deref().unwrap_or_else(|| ctx.fim());
    let method_names: Vec<(&str, u16)> = method_params
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i as u16))
        .collect();
    let class_params: Vec<SmolStr> = ctx
        .type_decl(owner)
        .type_params(db)
        .iter()
        .map(|tp| SmolStr::new(tp.name.as_str()))
        .collect();
    let class_names: Vec<(&str, u16)> = class_params
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i as u16))
        .collect();
    let tp_owner = if method_names.is_empty() {
        None
    } else {
        let Some(tp_owner) =
            vlie_hir_queries::method_type_param_owner(db, ctx.file, owner, member_index)
        else {
            return Throws::Unknown;
        };
        Some(tp_owner)
    };
    let solved = tp_owner.and_then(|tp_owner| {
        call.and_then(|c| ctx.in_progress.method_type_args.get(&c))
            .filter(|(o, _)| *o == tp_owner)
            .map(|(_, args)| args.as_slice())
    });
    let class_args = call.and_then(|c| invocation_class_args(ctx, c, owner));
    // Read only for a variable that needs it, which few calls throw.
    let enclosing = || {
        call.and_then(|c| invocation_receiver(ctx, c, owner))
            .map(|receiver| {
                vlie_inference_type_lookup::body_scope_type_lookup::EnclosingTypes::of(
                    ctx, owner, receiver,
                )
            })
            .unwrap_or_default()
    };
    resolve_all(throws.iter().map(|tr| {
        let ty = match tp_owner {
            Some(tp_owner) => vlie_inference_context::context::resolve_type_ref_with_type_params(
                db,
                fim,
                tr,
                &method_names,
                tp_owner,
                Some((class_names.as_slice(), owner)),
            ),
            None => vlie_inference_context::context::resolve_type_ref_with_type_params(
                db,
                fim,
                tr,
                &class_names,
                owner,
                Some((class_names.as_slice(), owner)),
            ),
        };
        let ty = vlie_inference_context::context::canonicalize_type_in_view(db, ctx.view, ty);
        // A variable of neither the method nor its class is an enclosing
        // class's, which the receiver's enclosing type binds (JLS 4.5.2).
        if let TypeKind::TypeParam { owner: of, .. } = ty.kind(db)
            && Some(*of) != tp_owner
            && *of != owner
        {
            return base_tid(db, enclosing().substitute(db, ty));
        }
        let ty = match (tp_owner, solved) {
            (Some(tp_owner), Some(args)) => {
                vlie_inference_context::utils::substitute_type_params(ctx, tp_owner, ty, args)
            }
            _ => ty,
        };
        let ty = match &class_args {
            Some(args) => {
                vlie_inference_context::utils::substitute_type_params(ctx, owner, ty, args)
            }
            None => ty,
        };
        base_tid(db, ty)
    }))
}

/// The superclass type of an anonymous class creation, reading an inferred
/// diamond supertype when present and falling back to the written clause.
fn anonymous_superclass<'db>(
    ctx: &InferenceContext<'db>,
    anonymous_type_id: TypeId<'db>,
) -> Option<Type<'db>> {
    if let DeclOrigin::Anonymous { anon_index, .. } = anonymous_type_id.origin(ctx.db)
        && let Some(&inferred) = ctx.in_progress.anonymous_supertypes.get(&anon_index)
    {
        return Some(inferred);
    }
    vlie_type_hierarchy::supertypes::anonymous_class_superclass(ctx.db, anonymous_type_id)
}

/// `owner`'s type arguments as the invocation `call` sees them: from its
/// receiver's type, the enclosing class's for an unqualified call, or the
/// created type for a class instance creation. `None` when they can't be
/// read, such as through a raw type, so the class's type variables stay.
fn invocation_class_args<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    owner: TypeId<'db>,
) -> Option<Vec<Type<'db>>> {
    if vlie_hir_queries::class_type_params(ctx.db, ctx.view, owner).is_empty() {
        return None;
    }
    // A `? super X` argument captures to a variable whose upper bound, and so
    // what a `throws` of it throws, is the declared bound and not `X`; this
    // reading gives `X`, so such a receiver leaves the variable unknown.
    let seen_from_type = |t: Type<'db>| {
        if matches!(t.kind(ctx.db), TypeKind::Applied { args, .. }
            if args.iter().any(|a| matches!(a, vlie_type_model::TypeArg::Contravariant(_))))
        {
            return None;
        }
        vlie_inference_member_attribution::member_access_and_type_resolution::owner_args_seen_from(
            ctx, t, owner,
        )
    };
    let seen_from = |expr: ExprId<'db>| match ctx.in_progress.expr_tys.get(expr) {
        Some(InferTy::Resolved(t)) => seen_from_type(*t),
        _ => None,
    };
    let args = match &ctx.bwsm.body.exprs[call] {
        Expr::Call {
            receiver: Some(r), ..
        } => seen_from(*r)?,
        Expr::Call { receiver: None, .. } => {
            vlie_inference_member_attribution::member_access_and_type_resolution::implicit_self_type_args_for_owner(ctx, owner)?
        }
        Expr::New { .. } => seen_from(call)?,
        Expr::NewAnonymous {
            anonymous_type_id, ..
        } => seen_from_type(anonymous_superclass(ctx, *anonymous_type_id)?)?,
        _ => return None,
    };
    (!args.is_empty()).then_some(args)
}

/// The type the invocation `call` reads a member of `owner` through: its
/// receiver's, the innermost enclosing class's that has the member for an
/// unqualified call, or the created type for a class instance creation.
fn invocation_receiver<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    owner: TypeId<'db>,
) -> Option<Type<'db>> {
    let typed = match &ctx.bwsm.body.exprs[call] {
        Expr::Call {
            receiver: Some(r), ..
        } => *r,
        Expr::Call { receiver: None, .. } => {
            return Some(vlie_inference_member_attribution::member_access_and_type_resolution::implicit_receiver_for_owner(
                ctx, owner,
            ));
        }
        Expr::New { .. } => call,
        Expr::NewAnonymous {
            anonymous_type_id, ..
        } => return anonymous_superclass(ctx, *anonymous_type_id),
        _ => return None,
    };
    match ctx.in_progress.expr_tys.get(typed) {
        Some(InferTy::Resolved(t)) => Some(*t),
        _ => None,
    }
}

/// The checked exceptions a lambda or method-reference argument can throw
/// (JLS 18.2.5): what escapes a lambda's body, or the referenced method's
/// `throws`. `None` for any other argument, outside Java, and for a lambda
/// whose body isn't typed yet or whose thrown exceptions can't be read.
pub fn callback_thrown<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
) -> Option<Vec<Type<'db>>> {
    if ctx.fim().language != Language::Java {
        return None;
    }
    let mut anchors = Anchors::resolve(ctx)?;
    let tids: Vec<TypeId<'db>> = match &ctx.bwsm.body.exprs[arg] {
        Expr::Lambda { body, .. } => {
            let body = *body;
            ctx.in_progress.expr_tys.get(body)?;
            let mut walker = Walker::new(ctx, anchors, Vec::new(), true, false, false);
            walker.walk(body);
            walker.escapes
        }
        Expr::MethodRef { .. } => {
            let (owner, idx) = ctx
                .in_progress
                .method_ref_resolutions
                .get(arg)
                .copied()
                .flatten()?;
            let Throws::Known(tids) = method_throws(ctx, owner, idx, None) else {
                return None;
            };
            tids.into_iter()
                .filter(|&t| anchors.is_checked(ctx.db, t))
                .collect()
        }
        _ => return None,
    };
    Some(tids.into_iter().map(|t| applied(ctx.db, t)).collect())
}

/// `tid` as a type with no type arguments, as an exception class is.
pub fn applied<'db>(db: &'db dyn vlie_salsa::Db, tid: TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: tid,
            args: Box::new([]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// `Known` when every thrown type names a class, and `Unknown` when one is a
/// type variable or doesn't resolve.
fn resolve_all<'db>(tids: impl Iterator<Item = Option<TypeId<'db>>>) -> Throws<'db> {
    match tids.collect::<Option<Vec<_>>>() {
        Some(tids) => Throws::Known(tids),
        None => Throws::Unknown,
    }
}

fn typeref_to_tid<'db>(ctx: &InferenceContext<'db>, tr: &TypeRef) -> Option<TypeId<'db>> {
    base_tid(
        ctx.db,
        resolve_type_ref_with_owner(
            ctx.db,
            ctx.fim(),
            tr,
            vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id(ctx),
        ),
    )
}

/// Resolve a `catch` clause exception type in the enclosing body scope (so
/// local exception classes and inherited nested exception types resolve
/// instead of turning the handler into `HandlerFrame::Unresolved`).
fn catch_typeref_to_tid<'db>(
    ctx: &InferenceContext<'db>,
    tr: &TypeRef,
    at: Option<rowan::TextSize>,
) -> Option<TypeId<'db>> {
    let ty = vlie_inference_member_attribution::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, tr, at);
    base_tid(ctx.db, ty).filter(|tid| !matches!(tid.origin(ctx.db), DeclOrigin::Error))
}

/// Resolve a type reference written in a method or constructor's `throws`
/// clause (or its type-parameter upper bounds) in declaration-header scope,
/// excluding local classes declared inside the body itself (JLS 6.3).
fn resolve_header_type_ref<'db>(
    ctx: &InferenceContext<'db>,
    tr: &TypeRef,
    own_type_params: &[vlie_item_tree::TypeParam],
    is_static: bool,
) -> Type<'db> {
    let method_tp_names: Vec<(&str, u16)> = own_type_params
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| Some((tp.name.as_str(), u16::try_from(i).ok()?)))
        .collect();
    let method_owner = (!method_tp_names.is_empty())
        .then(|| vlie_inference_type_lookup::body_scope_type_lookup::own_type_param_owner(ctx))
        .flatten();
    if !method_tp_names.is_empty() && method_owner.is_none() {
        return Type::new_error(ctx.db);
    }
    let own = method_owner.map(|o| (method_tp_names.as_slice(), o));
    if ctx.func.inner_class(ctx.db).is_some() {
        return vlie_inference_context::utils::resolve_inner_signature_type(ctx, own, tr);
    }
    let owner =
        vlie_inference_type_attribution::member_type_projection::enclosing_owner_type_id(ctx);
    let cls_tp = owner
        .filter(|_| !is_static)
        .map(|o| vlie_hir_queries::class_type_params(ctx.db, ctx.view, o))
        .unwrap_or_default();
    let cls_tp_names: Vec<(&str, u16)> = cls_tp
        .iter()
        .enumerate()
        .filter_map(|(i, tp)| Some((tp.name.as_str(), u16::try_from(i).ok()?)))
        .collect();
    let enclosing = owner.map(|o| (cls_tp_names.as_slice(), o));
    vlie_inference_context::context::resolve_type_ref_with_optional_type_params_scoped(
        ctx.db,
        ctx.fim(),
        tr,
        own,
        enclosing,
        None,
    )
}

/// Resolve a declared `throws` clause into concrete exception class `TypeId`s.
///
/// A type variable (`TypeKind::TypeParam`, or one of `extra_type_params` when
/// reading a constructor's `throws` from an initializer) is resolved through
/// its declared upper bounds to check for unresolved bounds, and contributes
/// no concrete class `TypeId` (no concrete exception class is a subtype of a
/// type variable in JLS 11.2.3). Only a genuinely unresolved type
/// (`TypeKind::Error` / `DeclOrigin::Error`) returns `None` so J23001 stays
/// silent instead of cascading.
fn resolve_throws_clause<'db>(
    ctx: &InferenceContext<'db>,
    throws: &[TypeRef],
    own_type_params: &[vlie_item_tree::TypeParam],
    is_static: bool,
    extra_type_params: &[vlie_item_tree::TypeParam],
) -> Option<Vec<TypeId<'db>>> {
    let mut out = Vec::new();
    for tr in throws {
        resolve_throws_entry(
            ctx,
            tr,
            own_type_params,
            is_static,
            extra_type_params,
            &mut out,
        )?;
    }
    Some(out)
}

fn resolve_throws_entry<'db>(
    ctx: &InferenceContext<'db>,
    tr: &TypeRef,
    own_type_params: &[vlie_item_tree::TypeParam],
    is_static: bool,
    extra_type_params: &[vlie_item_tree::TypeParam],
    out: &mut Vec<TypeId<'db>>,
) -> Option<()> {
    let db = ctx.db;
    if let TypeRef::Named {
        qualifier,
        name,
        type_args,
        ..
    } = tr.unannotated()
        && qualifier.is_empty()
        && type_args.is_empty()
        && let Some(tp) = extra_type_params.iter().find(|tp| tp.name == *name)
    {
        return verify_extra_type_param_bounds(
            ctx,
            tp,
            own_type_params,
            is_static,
            extra_type_params,
        );
    }
    let ty = resolve_header_type_ref(ctx, tr, own_type_params, is_static);
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => {
            if matches!(base.origin(db), DeclOrigin::Error) {
                return None;
            }
            if !out.contains(base) {
                out.push(*base);
            }
            Some(())
        }
        TypeKind::TypeParam { owner, index } => verify_type_param_bounds(ctx, *owner, *index),
        TypeKind::Error => None,
        _ => None,
    }
}

fn verify_extra_type_param_bounds<'db>(
    ctx: &InferenceContext<'db>,
    start: &vlie_item_tree::TypeParam,
    own_type_params: &[vlie_item_tree::TypeParam],
    is_static: bool,
    extra_type_params: &[vlie_item_tree::TypeParam],
) -> Option<()> {
    let mut seen: FxHashSet<&str> = FxHashSet::default();
    let mut pending = vec![start];
    while let Some(tp) = pending.pop() {
        if !seen.insert(tp.name.as_str()) {
            continue;
        }
        for bound in tp.bounds.iter() {
            if let TypeRef::Named {
                qualifier,
                name,
                type_args,
                ..
            } = bound.unannotated()
                && qualifier.is_empty()
                && type_args.is_empty()
                && let Some(next) = extra_type_params.iter().find(|p| p.name == *name)
            {
                pending.push(next);
                continue;
            }
            let ty = resolve_header_type_ref(ctx, bound, own_type_params, is_static);
            verify_bound_type(ctx, ty)?;
        }
    }
    Some(())
}

fn verify_type_param_bounds<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u16,
) -> Option<()> {
    let db = ctx.db;
    let mut seen = FxHashSet::default();
    let mut work = vec![(owner, index)];
    while let Some((cur_owner, cur_index)) = work.pop() {
        if !seen.insert((cur_owner, cur_index)) {
            continue;
        }
        let bounds = vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
            db, ctx.view, cur_owner, cur_index,
        )
        .unwrap_or_else(|| {
            vlie_inference_context::utils::resolve_type_param_bound_types(ctx, cur_owner, cur_index)
        });
        for bound in bounds {
            let mut stack = vec![bound];
            while let Some(cur) = stack.pop() {
                match cur.kind(db) {
                    TypeKind::Error => return None,
                    TypeKind::Applied { base, .. }
                        if matches!(base.origin(db), DeclOrigin::Error) =>
                    {
                        return None;
                    }
                    TypeKind::TypeParam { owner, index } => work.push((*owner, *index)),
                    TypeKind::Intersection(parts) => stack.extend(parts.iter().copied()),
                    _ => {}
                }
            }
        }
    }
    Some(())
}

fn verify_bound_type<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Option<()> {
    let db = ctx.db;
    let mut stack = vec![ty];
    while let Some(cur) = stack.pop() {
        match cur.kind(db) {
            TypeKind::Error => return None,
            TypeKind::Applied { base, .. } if matches!(base.origin(db), DeclOrigin::Error) => {
                return None;
            }
            TypeKind::TypeParam { owner, index } => {
                verify_type_param_bounds(ctx, *owner, *index)?;
            }
            TypeKind::Intersection(parts) => stack.extend(parts.iter().copied()),
            _ => {}
        }
    }
    Some(())
}

/// The declared `throws` set of the constructor `new T(..)` invokes when
/// overload selection recorded none for it, resolved *only when the choice is
/// unambiguous*: a source class with no explicit
/// constructor has an implicit default constructor that throws nothing
/// ([`Throws::Known`] empty), and a class with exactly one declared constructor
/// contributes that constructor's `throws`, whether declared in source or a
/// class file. When the type is unresolvable, or declares two or more constructors (overload resolution is
/// not modeled here), the result is [`Throws::Unknown`] — the analysis stays
/// sound rather than guessing which overload runs.
fn constructor_throws<'db>(ctx: &InferenceContext<'db>, type_ref: &TypeRef) -> Throws<'db> {
    let Some(owner) = typeref_to_tid(ctx, type_ref) else {
        return Throws::Unknown;
    };
    let file = match owner.origin(ctx.db) {
        DeclOrigin::Source(file) => file,
        // A class file lists every constructor, the default one included.
        DeclOrigin::Bytecode => {
            let members = ctx.type_decl(owner).members(ctx.db);
            let mut ctors = members.iter().filter(|m| {
                matches!(
                    m.kind,
                    vlie_declaration_types::MemberDeclKind::Constructor { .. }
                )
            });
            return match (ctors.next(), ctors.next()) {
                (Some(only), None) => method_throws(ctx, owner, only.member_index, None),
                _ => Throws::Unknown,
            };
        }
        _ => return Throws::Unknown,
    };
    let Some(sf) = ctx.db.lookup_file(file) else {
        return Throws::Unknown;
    };
    let tree = ctx.declarations(sf);
    let fqn = owner.fqn(ctx.db);
    let Some(loc) = vlie_declaration_index::locate_class_path(tree, &fqn.class_path) else {
        return Throws::Unknown;
    };
    let Some(cls) = vlie_declaration_index::navigate_class_item(tree, &loc) else {
        return Throws::Unknown;
    };
    let ctor_indices: Vec<usize> = cls
        .members
        .iter()
        .enumerate()
        .filter(|(_, m)| matches!(m, MemberItem::Constructor(_)))
        .map(|(i, _)| i)
        .collect();
    match ctor_indices.as_slice() {
        // Implicit default constructor: throws nothing.
        [] => Throws::Known(Vec::new()),
        // Exactly one constructor: unambiguous.
        [idx] => method_throws(ctx, owner, *idx as u32, None),
        // Overloaded constructors: which one runs is not resolved here.
        _ => Throws::Unknown,
    }
}

/// The enclosing body's declared `throws` `TypeId`s, or `None` when they can't
/// be read, such as an anonymous-class method whose `throws` names a type that
/// doesn't resolve, in which case J23001 is skipped to stay sound.
fn enclosing_declared_throws<'db>(ctx: &InferenceContext<'db>) -> Option<Vec<TypeId<'db>>> {
    if let Some(step) = ctx.func.inner_step(ctx.db) {
        return inner_member_throws(ctx, step);
    }
    let Some(sf) = ctx.db.lookup_file(ctx.func.file(ctx.db)) else {
        return Some(Vec::new());
    };
    let tree = ctx.declarations(sf);
    let cls = vlie_declaration_index::navigate_class_item(tree, ctx.func.item_loc(ctx.db)?)?;
    let member = ctx
        .func
        .member(ctx.db)
        .and_then(|index| cls.members.get(index as usize));
    match member {
        Some(MemberItem::Method(m)) => resolve_throws_clause(
            ctx,
            &m.throws,
            &m.type_params,
            m.modifiers.contains(vlie_item_tree::Modifiers::STATIC),
            &[],
        ),
        Some(MemberItem::Constructor(c)) => {
            resolve_throws_clause(ctx, &c.throws, &c.type_params, false, &[])
        }
        Some(MemberItem::Initializer(i)) if !i.is_static => instance_initializer_throws(ctx, cls),
        Some(MemberItem::Field(f)) if !f.modifiers.contains(vlie_item_tree::Modifiers::STATIC) => {
            instance_initializer_throws(ctx, cls)
        }
        // A static initializer or a static field's initializer may throw no
        // checked exception (JLS 11.2.3).
        _ => Some(Vec::new()),
    }
}

/// What the member `step` of an anonymous or local class may throw (JLS
/// 11.2.3): a method what its own `throws` declares, a static initializer or
/// a static field's initializer nothing, an anonymous class's instance
/// initializer or instance field's initializer what its creation may throw
/// where it is written, and a local class's what every constructor declares.
/// `None` when that set can't be read, which turns the check off, so it
/// never reports what the body may throw.
fn inner_member_throws<'db>(
    ctx: &InferenceContext<'db>,
    step: vlie_hir_queries::InnerStep,
) -> Option<Vec<TypeId<'db>>> {
    // A default constructor declares no `throws` (JLS 8.8.9), so whatever
    // its `super()` call throws is reported.
    if step.member == vlie_hir_queries::InnerMember::DefaultConstructor {
        return Some(Vec::new());
    }
    if matches!(step.member, vlie_hir_queries::InnerMember::Method(_)) {
        return match vlie_hir_queries::inner_member_item(ctx.db, ctx.func)? {
            vlie_item_tree::MemberItem::Method(method) => resolve_throws_clause(
                ctx,
                &method.throws,
                &method.type_params,
                method.modifiers.contains(vlie_item_tree::Modifiers::STATIC),
                &[],
            ),
            vlie_item_tree::MemberItem::Constructor(constructor) => resolve_throws_clause(
                ctx,
                &constructor.throws,
                &constructor.type_params,
                false,
                &[],
            ),
            _ => None,
        };
    }
    if vlie_hir_queries::is_static_inner_member(ctx.db, ctx.func) {
        return Some(Vec::new());
    }
    let creator = vlie_hir_queries::declaring_function(ctx.db, ctx.func);
    match step.class {
        vlie_hir_queries::InnerClass::Anonymous(anon_index) => {
            vlie_inference_interface::body_inference_hooks::inference_cyclic(ctx.db, creator)
                .anonymous_creation_throws(anon_index)
                .flatten()
                .map(|slice| slice.to_vec())
        }
        vlie_hir_queries::InnerClass::Local(local_index) => {
            let body = &vlie_hir_queries::function_body(ctx.db, creator).body;
            let class = vlie_hir_queries::local_class_type_id(ctx.db, body, creator, local_index)?;
            let item = vlie_hir_queries::local_class_item(ctx.db, class)?;
            instance_initializer_throws(ctx, &item)
        }
    }
}

/// What an instance initializer or instance field initializer of a named
/// class may throw: a checked exception every constructor declares, and
/// nothing when the class declares no constructor (JLS 11.2.3). Returns
/// `None` when any constructor's `throws` clause names an unresolved type.
fn instance_initializer_throws<'db>(
    ctx: &InferenceContext<'db>,
    cls: &vlie_item_tree::ClassItem,
) -> Option<Vec<TypeId<'db>>> {
    let constructors: Option<Vec<Vec<TypeId<'db>>>> = cls
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Constructor(c) => Some(resolve_throws_clause(
                ctx,
                &c.throws,
                &[],
                false,
                &c.type_params,
            )),
            _ => None,
        })
        .collect();
    let constructors = constructors?;
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    let mut subtype = |sub: TypeId<'db>, sup: TypeId<'db>| {
        let mk = |t: TypeId<'db>| {
            Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: t,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            )
        };
        sub == sup || checker.is_subtype(mk(sub), mk(sup))
    };
    let mut covered = Vec::new();
    for &candidate in constructors.iter().flatten() {
        if !covered.contains(&candidate)
            && constructors
                .iter()
                .all(|declared| declared.iter().any(|&d| subtype(candidate, d)))
        {
            covered.push(candidate);
        }
    }
    Some(covered)
}

/// Check exceptions.
pub fn check_exceptions(ctx: &mut InferenceContext<'_>) {
    if ctx.fim().language != Language::Java {
        return;
    }
    let Some(root) = ctx.bwsm.body.body_expr else {
        return;
    };
    let Some(mut anchors) = Anchors::resolve(ctx) else {
        return;
    };
    check_multicatch_disjoint(ctx, &mut anchors);
    let Some(mut declared) = enclosing_declared_throws(ctx) else {
        return;
    };
    // A processor plugin may let the body throw what its `throws` clause
    // doesn't declare, as `@SneakyThrows` does; callers still read the
    // clause alone (ADR-0687, REQ-1472).
    if let Some(sneaky) = vlie_inference_expressions::processor_facts::sneaky_throws(ctx) {
        declared.extend(sneaky);
    }

    let check_unreachable_catch = ctx.check_enabled(DiagnosticKind::UnreachableCatch);
    if check_unreachable_catch {
        vlie_runtime::counters::record_check(DiagnosticKind::UnreachableCatch);
    }
    let check_interruptible_resource =
        ctx.check_enabled(DiagnosticKind::TryResourceCloseMayBeInterrupted);
    if check_interruptible_resource {
        vlie_runtime::counters::record_check(DiagnosticKind::TryResourceCloseMayBeInterrupted);
    }

    let mut walker = Walker::new(
        ctx,
        anchors,
        declared,
        false,
        check_unreachable_catch,
        check_interruptible_resource,
    );
    walker.walk(root);
    let Walker {
        diags, creations, ..
    } = walker;
    ctx.in_progress.diagnostics.extend(diags);
    ctx.in_progress.anonymous_creation_throws.extend(creations);
}

/// J23008: two alternatives of a multi-catch where one is a subclass of the
/// other, reported at the later of the two (JLS 14.20). The alternatives'
/// positions are the `catch` clause's own types, which lowering records.
fn check_multicatch_disjoint<'db>(ctx: &mut InferenceContext<'db>, anchors: &mut Anchors<'db>) {
    let clauses: Vec<(ExprId<'db>, Vec<TypeId<'db>>)> = ctx
        .bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Try { catches, .. } => Some(catches.iter()),
            _ => None,
        })
        .flatten()
        .filter(|c| c.exception_types.len() > 1)
        .filter_map(|c| {
            let at = ctx.expr_position(c.body);
            let types = c
                .exception_types
                .iter()
                .map(|tr| catch_typeref_to_tid(ctx, tr, at))
                .collect::<Option<Vec<_>>>()?;
            Some((c.body, types))
        })
        .collect();
    let mut found = Vec::new();
    for (body, types) in clauses {
        let Some(site) = ctx.java_sites().catch_clause(&body) else {
            continue;
        };
        let ranges = site.alternatives_in_body();
        if ranges.len() != types.len() {
            continue;
        }
        let db = ctx.db;
        for j in 1..types.len() {
            let related = (0..j).find_map(|i| {
                if anchors.subtype(db, types[j], types[i]) {
                    Some((types[j], types[i]))
                } else if anchors.subtype(db, types[i], types[j]) {
                    Some((types[i], types[j]))
                } else {
                    None
                }
            });
            if let Some((sub, sup)) = related {
                found.push(Diagnostic::with_args(
                    DiagnosticKind::MultiCatchAlternativesRelated,
                    ranges[j],
                    [simple_name(ctx, sub), simple_name(ctx, sup)],
                ));
            }
        }
    }
    ctx.in_progress.diagnostics.extend(found);
}

/// A `try` statement's active `catch` handler frame.
enum HandlerFrame<'db> {
    /// Every `catch` clause type resolved to a known class.
    Known(Vec<TypeId<'db>>),
    /// At least one `catch` clause named an unresolved type, which may cover
    /// any checked exception thrown by the `try` body.
    Unresolved,
}

/// Handlers, declared throws, and catch bindings belong to one method or lambda.
#[derive(Default)]
struct ExceptionScope<'db> {
    /// The checked exceptions the body may throw: the enclosing method's
    /// `throws`, or a lambda's function type's (JLS 11.2.3). `None` when a
    /// lambda's function type can't be read, which reports none.
    declared: Option<Vec<TypeId<'db>>>,
    /// Stack of active `catch` handler frames, innermost last.
    handlers: Vec<HandlerFrame<'db>>,
    /// Stack of active precise-rethrow narrowings (JLS §11.2.3), innermost
    /// last: while walking a `catch` body, its parameter's raw declared type
    /// (`Throwable`, or a multi-catch's LUB) is replaced by the actual set of
    /// checked types the corresponding `try` body can throw, intersected
    /// with the catch's own declared type(s). Without this, `catch
    /// (Throwable t) { ... throw t; }` — a common defensive rethrow —
    /// reports `t`'s broad declared type as an unreported exception even
    /// when the enclosing method's `throws` clause covers everything the
    /// try body could actually raise.
    ///
    /// Simplification: does not check that the catch parameter is
    /// effectively final (JLS's own precondition for this rule) — reassigning
    /// a catch parameter before rethrowing it is vanishingly rare in real
    /// code, and this analysis only ever needs to be sound against false
    /// *positives*, so an unusual reassignment merely risks a missed true
    /// positive, not a new false one.
    precise_rethrow: Vec<(BindingId<'db>, Vec<TypeId<'db>>)>,
}

enum WalkTask<'a, 'db> {
    Visit(HirNode<'db>),
    CheckInvocation(ExprId<'db>),
    CheckCreation(ExprId<'db>),
    FinishTryBody {
        catches: &'a [CatchClause<'db>],
        finally: Option<ExprId<'db>>,
        thrown: Vec<TypeId<'db>>,
    },
    EnterCatch {
        body: ExprId<'db>,
        binding: BindingId<'db>,
        narrowed: Vec<TypeId<'db>>,
    },
    LeaveCatch,
    LeaveLambda(Box<ExceptionScope<'db>>),
}

const _: () = assert!(size_of::<WalkTask<'_, '_>>() <= 64);

/// A step of [`Walker::collect_thrown`].
enum ThrownTask<'a, 'db> {
    Visit(HirNode<'db>),
    /// Leaves a nested `try` block: the types collected from `start` on are
    /// what `body` throws, and `known` reflects only `body` (while
    /// `outer_known` holds the enclosing block's flag before entering `body`).
    FinishTryBody {
        body: ExprId<'db>,
        start: usize,
        outer_known: bool,
        catches: &'a [CatchClause<'db>],
        finally: Option<ExprId<'db>>,
    },
    EnterCatch {
        body: ExprId<'db>,
        binding: BindingId<'db>,
        narrowed: Vec<TypeId<'db>>,
    },
    LeaveCatch,
}

struct ThrownState<'a, 'db> {
    tasks: Vec<ThrownTask<'a, 'db>>,
    thrown: Vec<TypeId<'db>>,
    known: bool,
}

fn dedup_tids<'db>(tids: &mut Vec<TypeId<'db>>) {
    if tids.len() <= 1 {
        return;
    }
    let mut seen = FxHashSet::default();
    tids.retain(|&t| seen.insert(t));
}

struct Walker<'a, 'db> {
    ctx: &'a InferenceContext<'db>,
    anchors: Anchors<'db>,
    scope: ExceptionScope<'db>,
    /// Collect what escapes the body into `escapes` instead of reporting it.
    collect: bool,
    check_unreachable_catch: bool,
    check_interruptible_resource: bool,
    /// Memoized `(thrown, fully_known)` results of `collect_thrown` per `try`
    /// body expression so nested `try` / try-with-resources walks stay linear.
    thrown_cache: FxHashMap<ExprId<'db>, (Box<[TypeId<'db>]>, bool)>,
    /// The checked exceptions that escape the body, when collecting.
    escapes: Vec<TypeId<'db>>,
    diags: Vec<Diagnostic>,
    /// What each anonymous class creation the walk reached may throw, by the
    /// class's index (see `InferenceResult::anonymous_creation_throws`).
    creations: Vec<(u32, Option<Box<[TypeId<'db>]>>)>,
}

impl<'a, 'db> Walker<'a, 'db> {
    fn new(
        ctx: &'a InferenceContext<'db>,
        anchors: Anchors<'db>,
        declared: Vec<TypeId<'db>>,
        collect: bool,
        check_unreachable_catch: bool,
        check_interruptible_resource: bool,
    ) -> Self {
        Self {
            ctx,
            anchors,
            scope: ExceptionScope {
                declared: Some(declared),
                ..ExceptionScope::default()
            },
            collect,
            check_unreachable_catch,
            check_interruptible_resource,
            thrown_cache: FxHashMap::default(),
            escapes: Vec::new(),
            diags: Vec::new(),
            creations: Vec::new(),
        }
    }

    fn db(&self) -> &'db dyn vlie_salsa::Db {
        self.ctx.db
    }

    /// Whether a raised checked `tid` is handled by any enclosing `catch` or the
    /// body's declared `throws` (a handler/declared type that is a supertype of
    /// it). A body whose declared set can't be read handles everything.
    fn handled(&mut self, tid: TypeId<'db>) -> bool {
        let db = self.db();
        match &self.scope.declared {
            None => return true,
            Some(declared) => {
                if declared.iter().any(|&c| self.anchors.subtype(db, tid, c)) {
                    return true;
                }
            }
        }
        // Clone-free scan of the handler stack.
        for i in 0..self.scope.handlers.len() {
            let hit = match &self.scope.handlers[i] {
                HandlerFrame::Unresolved => true,
                HandlerFrame::Known(caught) => {
                    caught.iter().any(|&c| self.anchors.subtype(db, tid, c))
                }
            };
            if hit {
                return true;
            }
        }
        false
    }

    /// J23005: the implicit `close()` of a resource that declares its
    /// variable throws a checked exception not handled by the statement's own
    /// catches, an enclosing handler, or the method's `throws`, reported at
    /// the resource, as javac's `Flow` reports
    /// `unreported.exception.implicit.close` at the resource variable.
    fn report_implicit_close(&mut self, tid: TypeId<'db>, close: ExprId<'db>) {
        if !self.anchors.is_checked(self.db(), tid) {
            return;
        }
        if self.handled(tid) {
            return;
        }
        if self.collect {
            self.escape(tid);
            return;
        }
        let name = simple_name(self.ctx, tid);
        self.diags.push(Diagnostic::with_args(
            DiagnosticKind::UnreportedExceptionImplicitClose,
            self.ctx.expr_diagnostic_range(close),
            [name],
        ));
    }

    /// J23010, javac's `try` lint: the `close()` of a resource variable's
    /// type, other than `AutoCloseable` itself, throws `InterruptedException`
    /// or a supertype of it, as the type views the method (`thrown`), which
    /// javac's `Attr.checkAutoCloseable` checks for each resource variable
    /// and reports at the variable.
    fn check_interruptible_resource(
        &mut self,
        close: ExprId<'db>,
        binding: vlie_hir_queries::BindingId<'db>,
        thrown: &[TypeId<'db>],
    ) {
        let kind = DiagnosticKind::TryResourceCloseMayBeInterrupted;
        let db = self.db();
        if !self.check_interruptible_resource {
            return;
        }
        let Some(InferTy::Resolved(ty)) = self.ctx.binding_types.get(&binding).cloned() else {
            return;
        };
        if ty.has_error(db) {
            return;
        }
        let TypeKind::Applied { base, .. } = ty.kind(db) else {
            return;
        };
        if resolve_fqn(self.ctx, "AutoCloseable") == Some(*base) {
            return;
        }
        let Some(interrupted) = resolve_fqn(self.ctx, "InterruptedException") else {
            return;
        };
        if !thrown
            .iter()
            .any(|&t| self.anchors.subtype(db, interrupted, t))
        {
            return;
        }
        let range = self.ctx.expr_diagnostic_range(close);
        let mut diagnostic = Diagnostic::with_args(
            kind,
            range,
            [SmolStr::new(self.ctx.type_printer().display_type(ty))],
        );
        if let Some(name) = self.ctx.bwsm.source_map.binding_name_range_in_body(binding) {
            diagnostic = diagnostic.with_reported_at(name.start());
        }
        self.diags.push(diagnostic);
    }

    /// Records `tid` as escaping the body, once.
    fn escape(&mut self, tid: TypeId<'db>) {
        if !self.escapes.contains(&tid) {
            self.escapes.push(tid);
        }
    }

    fn report_escape(&mut self, tid: TypeId<'db>, at: ExprId<'db>) {
        if !self.anchors.is_checked(self.db(), tid) {
            return;
        }
        if self.handled(tid) {
            return;
        }
        if self.collect {
            self.escape(tid);
            return;
        }
        let name = simple_name(self.ctx, tid);
        let range = self.ctx.expr_diagnostic_range(at);
        // A default constructor's `super()` is javac's
        // `unreported.exception.default.constructor` (`Flow.FlowAnalyzer`
        // marks the constructor `GENERATEDCONSTR`), at the class.
        let diagnostic = if vlie_hir_queries::is_default_constructor(self.db(), self.ctx.func) {
            // The class the constructor belongs to, a local one included.
            let class_name =
                match vlie_inference_type_lookup::body_scope_type_lookup::enclosing_class_type(
                    self.ctx,
                )
                .kind(self.db())
                {
                    TypeKind::Applied { base, .. } => simple_name(self.ctx, *base),
                    _ => SmolStr::default(),
                };
            Diagnostic::with_args(
                DiagnosticKind::UnreportedExceptionDefaultConstructor,
                range,
                [class_name, name],
            )
        } else {
            Diagnostic::with_args(DiagnosticKind::UnreportedCheckedException, range, [name])
        };
        self.diags.push(diagnostic);
    }

    /// If `e` is a bare reference to the innermost active precise-rethrow
    /// binding (JLS §11.2.3), returns its narrowed checked-type set.
    fn precise_rethrow_types(&self, e: ExprId<'db>) -> Option<Vec<TypeId<'db>>> {
        let binding = self.ctx.resolve_local(e)?;
        self.scope
            .precise_rethrow
            .iter()
            .rev()
            .find(|(b, _)| *b == binding)
            .map(|(_, types)| types.clone())
    }

    fn walk(&mut self, root: ExprId<'db>) {
        use WalkTask::*;

        let mut tasks = vec![Visit(HirNode::Expr(root))];
        while let Some(task) = tasks.pop() {
            match task {
                Visit(node) => self.visit(node, &mut tasks),
                CheckInvocation(expr) => self.check_invocation(expr),
                CheckCreation(expr) => self.check_creation(expr),
                FinishTryBody {
                    catches,
                    finally,
                    thrown,
                } => {
                    self.finish_try_body(catches, finally, &thrown, &mut tasks);
                }
                EnterCatch {
                    body,
                    binding,
                    narrowed,
                } => {
                    self.scope.precise_rethrow.push((binding, narrowed));
                    tasks.push(LeaveCatch);
                    tasks.push(Visit(HirNode::Expr(body)));
                }
                LeaveCatch => {
                    self.scope.precise_rethrow.pop();
                }
                LeaveLambda(scope) => self.scope = *scope,
            }
        }
    }

    fn visit(&mut self, node: HirNode<'db>, tasks: &mut Vec<WalkTask<'a, 'db>>) {
        use WalkTask::*;

        let hir = &self.ctx.bwsm.body;
        if let HirNode::Expr(expr) = node {
            match &hir.exprs[expr] {
                Expr::Throw(e) => {
                    if let Some(narrowed) = self.precise_rethrow_types(*e) {
                        for tid in narrowed {
                            self.report_escape(tid, expr);
                        }
                    } else if let Some(tid) = self.expr_tid(*e) {
                        self.report_escape(tid, expr);
                    }
                }
                Expr::New { args, outer, .. } | Expr::NewAnonymous { args, outer, .. } => {
                    // Check the constructor between the qualifier of an
                    // `outer.new Inner()` and the arguments.
                    tasks.extend(args.iter().rev().map(|&arg| Visit(HirNode::Expr(arg))));
                    tasks.push(CheckCreation(expr));
                    if let Some(outer) = outer {
                        tasks.push(Visit(HirNode::Expr(*outer)));
                    }
                    return;
                }
                Expr::Call {
                    receiver,
                    args,
                    outer,
                    ..
                } => {
                    // Check the invocation between its enclosing instance
                    // expression and its receiver and arguments.
                    tasks.extend(args.iter().rev().map(|&arg| Visit(HirNode::Expr(arg))));
                    if let Some(receiver) = receiver {
                        tasks.push(Visit(HirNode::Expr(*receiver)));
                    }
                    tasks.push(CheckInvocation(expr));
                    if let Some(outer) = outer {
                        tasks.push(Visit(HirNode::Expr(*outer)));
                    }
                    return;
                }
                Expr::Try {
                    body,
                    catches,
                    finally,
                    ..
                } => {
                    self.enter_try_body(*body, catches, *finally, tasks);
                    return;
                }
                Expr::Lambda { body, .. } => {
                    if !self.collect {
                        self.check_lambda(expr, *body, tasks);
                    }
                    return;
                }
                Expr::MethodRef { .. } if !self.collect => self.check_method_ref(expr),
                _ => {}
            }
        }

        let first = tasks.len();
        each_evaluated_child(hir, node, |child| tasks.push(Visit(child)));
        tasks[first..].reverse();
    }

    fn check_invocation(&mut self, expr: ExprId<'db>) {
        let Some((owner, idx)) = self.invoked(expr) else {
            return;
        };
        let Throws::Known(tids) = method_throws(self.ctx, owner, idx, Some(expr)) else {
            return;
        };

        // A declared resource's implicit close is J23005. An expression
        // resource's is J23001 at the expression, like any call.
        if let Some(&vlie_hir_queries::ResourceClose::Declared(binding)) =
            self.ctx.bwsm.source_map.resource_close(&expr)
        {
            if !self.collect {
                self.check_interruptible_resource(expr, binding, &tids);
            }
            for tid in tids {
                self.report_implicit_close(tid, expr);
            }
        } else {
            for tid in tids {
                self.report_escape(tid, expr);
            }
        }
    }

    fn check_creation(&mut self, expr: ExprId<'db>) {
        // The selected constructor's throws are checked before its
        // arguments (JLS 11.2.1, 15.9.3, 15.9.5.1).
        if let Some(&(owner, idx)) = self.ctx.in_progress.constructor_resolutions.get(&expr)
            && let Throws::Known(tids) = method_throws(self.ctx, owner, idx, Some(expr))
        {
            for tid in tids {
                self.report_escape(tid, expr);
            }
        }
        if !self.collect
            && let Expr::NewAnonymous {
                anonymous_type_id, ..
            } = &self.ctx.bwsm.body.exprs[expr]
            && let DeclOrigin::Anonymous { anon_index, .. } = anonymous_type_id.origin(self.db())
        {
            // Anonymous initializers read back what may escape at
            // their creation site (JLS 11.2.3).
            let allowed = if self
                .scope
                .handlers
                .iter()
                .any(|h| matches!(h, HandlerFrame::Unresolved))
            {
                None
            } else {
                self.scope.declared.as_ref().map(|declared| {
                    declared
                        .iter()
                        .chain(self.scope.handlers.iter().flat_map(|h| match h {
                            HandlerFrame::Known(caught) => caught.as_slice(),
                            HandlerFrame::Unresolved => &[],
                        }))
                        .copied()
                        .collect()
                })
            };
            self.creations.push((anon_index, allowed));
        }
    }

    fn enter_try_body(
        &mut self,
        body: ExprId<'db>,
        catches: &'a [CatchClause<'db>],
        finally: Option<ExprId<'db>>,
        tasks: &mut Vec<WalkTask<'a, 'db>>,
    ) {
        let ctx: &InferenceContext<'db> = self.ctx;
        let caught = catches
            .iter()
            .flat_map(|c| {
                let at = ctx.expr_position(c.body);
                c.exception_types
                    .iter()
                    .map(move |tr| catch_typeref_to_tid(ctx, tr, at))
            })
            .collect::<Option<Vec<_>>>()
            .map_or(HandlerFrame::Unresolved, HandlerFrame::Known);

        // J23003 includes implicit resource closes: they are invocations in
        // the finally block of a synthesized try nested inside this body.
        // Precise rethrow uses all the known thrown types even when some
        // callees are unresolved. Using a catch's broad declared type when
        // the thrown set is incomplete would over-report.
        let (thrown, fully_known) = self.collect_thrown(body);
        if !self.collect && fully_known {
            self.check_never_thrown(&thrown, catches);
        }

        self.scope.handlers.push(caught);
        tasks.push(WalkTask::FinishTryBody {
            catches,
            finally,
            thrown,
        });
        tasks.push(WalkTask::Visit(HirNode::Expr(body)));
    }

    fn finish_try_body(
        &mut self,
        catches: &[CatchClause<'db>],
        finally: Option<ExprId<'db>>,
        thrown: &[TypeId<'db>],
        tasks: &mut Vec<WalkTask<'a, 'db>>,
    ) {
        self.scope.handlers.pop();
        // The catch bodies and finally all run under the outer handlers.
        if let Some(finally) = finally {
            tasks.push(WalkTask::Visit(HirNode::Expr(finally)));
        }
        let narrowed_clauses = self.narrowed_catch_types(thrown, catches);
        for (c, narrowed) in catches.iter().zip(narrowed_clauses).rev() {
            tasks.push(WalkTask::EnterCatch {
                body: c.body,
                binding: c.binding,
                narrowed,
            });
        }
    }

    /// The interface a lambda or method reference converts to: the type it
    /// is recorded as when passed as an argument, else its assignment
    /// target.
    fn function_target(&self, expr: ExprId<'db>) -> Option<Type<'db>> {
        match self.ctx.in_progress.expr_tys.get(expr) {
            Some(InferTy::Resolved(t)) if matches!(t.kind(self.db()), TypeKind::Applied { .. }) => {
                Some(*t)
            }
            _ => self.ctx.in_progress.assignment_targets.get(&expr).copied(),
        }
    }

    /// The checked exceptions the function type of `expr`'s target declares,
    /// or `None` when the target or its `throws` can't be read.
    fn function_throws(&self, expr: ExprId<'db>) -> Option<Vec<TypeId<'db>>> {
        self.function_target(expr)
            .and_then(|t| {
                vlie_inference_overload_applicability::functional_descriptors::function_type(
                    t, self.ctx,
                )
            })
            .and_then(|f| {
                f.thrown
                    .iter()
                    .map(|t| base_tid(self.db(), *t))
                    .collect::<Option<Vec<_>>>()
            })
    }

    /// J23007: a method reference whose method declares a checked exception
    /// its function type's `throws` doesn't cover (JLS 15.13.2).
    fn check_method_ref(&mut self, mref: ExprId<'db>) {
        let Some(&Some((owner, idx))) = self.ctx.in_progress.method_ref_resolutions.get(mref)
        else {
            return;
        };
        let Throws::Known(thrown) = method_throws(self.ctx, owner, idx, None) else {
            return;
        };
        let Some(declared) = self.function_throws(mref) else {
            return;
        };
        let db = self.db();
        let uncovered: Vec<TypeId<'db>> = thrown
            .into_iter()
            .filter(|&t| {
                self.anchors.is_checked(db, t)
                    && !declared.iter().any(|&d| self.anchors.subtype(db, t, d))
            })
            .collect();
        if uncovered.is_empty() {
            return;
        }
        let names: Vec<String> = uncovered
            .iter()
            .map(|&t| simple_name(self.ctx, t).to_string())
            .collect();
        self.diags.push(Diagnostic::with_args(
            DiagnosticKind::MethodReferenceThrowsIncompatible,
            self.ctx.expr_diagnostic_range(mref),
            [SmolStr::from(names.join(", "))],
        ));
    }

    /// Checks a lambda against its function type's throws (JLS 11.2.3).
    /// Enclosing handlers and precise-rethrow bindings apply again on exit.
    fn check_lambda(
        &mut self,
        lambda: ExprId<'db>,
        body: ExprId<'db>,
        tasks: &mut Vec<WalkTask<'a, 'db>>,
    ) {
        let scope = ExceptionScope {
            declared: self.function_throws(lambda),
            ..ExceptionScope::default()
        };
        let enclosing_scope = std::mem::replace(&mut self.scope, scope);
        tasks.push(WalkTask::LeaveLambda(Box::new(enclosing_scope)));
        tasks.push(WalkTask::Visit(HirNode::Expr(body)));
    }

    /// The method or constructor the call `call` invokes: a method's
    /// resolution, or for `this(...)` and `super(...)`, written or implicit,
    /// the constructor overload selection picked (JLS 8.8.7.1, 11.2.1).
    fn invoked(&self, call: ExprId<'db>) -> Option<(TypeId<'db>, u32)> {
        let progress = &self.ctx.in_progress;
        progress
            .call_resolutions
            .get(call)
            .copied()
            .flatten()
            .or_else(|| {
                matches!(
                    &self.ctx.bwsm.body.exprs[call],
                    Expr::Call { receiver: None, method_name, .. }
                        if method_name == "this" || method_name == "super"
                )
                .then(|| progress.constructor_resolutions.get(&call).copied())
                .flatten()
            })
    }

    fn expr_tid(&self, e: ExprId<'db>) -> Option<TypeId<'db>> {
        match self.ctx.in_progress.expr_tys.get(e) {
            Some(InferTy::Resolved(t)) => base_tid(self.db(), *t),
            _ => None,
        }
    }

    /// J23003: flag single-type `catch`es of a checked exception the try body
    /// provably cannot throw. `thrown` must be the body's fully known set.
    fn check_never_thrown(
        &mut self,
        thrown: &[TypeId<'db>],
        catches: &[vlie_hir_queries::CatchClause<'db>],
    ) {
        let db = self.db();
        for c in catches {
            // Multi-catch alternatives are a warning, not this error — skip.
            if c.exception_types.len() != 1 {
                continue;
            }
            let Some(caught) = catch_typeref_to_tid(
                self.ctx,
                &c.exception_types[0],
                self.ctx.expr_position(c.body),
            ) else {
                continue;
            };
            if !self.anchors.is_checked(db, caught) {
                continue;
            }
            // `catch (Exception|Throwable)` can always catch an unchecked throw —
            // exempt any handler broad enough to catch RuntimeException.
            if self
                .anchors
                .runtime
                .is_some_and(|rt| self.anchors.subtype(db, rt, caught))
            {
                continue;
            }
            // Related (either direction) to some thrown type ⇒ possibly thrown.
            let related = thrown.iter().any(|&s| {
                self.anchors.subtype(db, s, caught) || self.anchors.subtype(db, caught, s)
            });
            if !related {
                let name = simple_name(self.ctx, caught);
                let range = self
                    .catch_header(c.body)
                    .unwrap_or_else(|| self.ctx.expr_diagnostic_range(c.body));
                self.diags.push(Diagnostic::with_args(
                    DiagnosticKind::ExceptionNeverThrownInTry,
                    range,
                    [name],
                ));
            }
        }
        self.check_unreachable_catch(thrown, catches);
    }

    /// The `catch (T e)` header of the clause whose block is `body`, which a
    /// clause error covers because javac reports it at `catch` (ADR-0531).
    fn catch_header(&self, body: ExprId<'db>) -> Option<rowan::TextRange> {
        self.ctx.java_sites().catch_clause(&body)?.header_in_body()
    }

    /// The `UnreachableCatch` warning: a catch clause of a checked type the
    /// `try` can throw, every thrown type of which an earlier clause already
    /// catches (JLS 11.2.3). `Exception` and `Throwable` are exempt, as are
    /// the clauses `J23003` and `J23004` report. Runs only when the thrown set
    /// is fully known, because a thrown type missed would make a reachable
    /// clause look unreachable.
    fn check_unreachable_catch(
        &mut self,
        thrown: &[TypeId<'db>],
        catches: &[vlie_hir_queries::CatchClause<'db>],
    ) {
        let db = self.db();
        if !self.check_unreachable_catch {
            return;
        }
        let exception = resolve_fqn(self.ctx, "Exception");
        let mut caught_before: Vec<TypeId<'db>> = Vec::new();
        for c in catches {
            let at = self.ctx.expr_position(c.body);
            let alternatives: Vec<TypeId<'db>> = c
                .exception_types
                .iter()
                .filter_map(|tr| catch_typeref_to_tid(self.ctx, tr, at))
                .collect();
            if alternatives.len() != c.exception_types.len() {
                // An unresolved alternative hides what this clause catches.
                return;
            }
            for &caught in &alternatives {
                let exempt = caught == self.anchors.throwable
                    || Some(caught) == exception
                    || !self.anchors.is_checked(db, caught)
                    || caught_before
                        .iter()
                        .any(|&earlier| self.anchors.subtype(db, caught, earlier));
                if exempt {
                    continue;
                }
                let mut catchable: Vec<TypeId<'db>> = Vec::new();
                for &s in thrown {
                    let narrowed = if self.anchors.subtype(db, s, caught) {
                        s
                    } else if self.anchors.subtype(db, caught, s) {
                        caught
                    } else {
                        continue;
                    };
                    if !catchable.contains(&narrowed) {
                        catchable.push(narrowed);
                    }
                }
                let all_caught = !catchable.is_empty()
                    && catchable.iter().all(|&t| {
                        caught_before
                            .iter()
                            .any(|&earlier| self.anchors.subtype(db, t, earlier))
                    });
                if all_caught
                    && let Some(&at) = self.ctx.bwsm.source_map.catch_keyword_in_body(&c.binding)
                {
                    let names: Vec<String> = catchable
                        .iter()
                        .map(|&t| simple_name(self.ctx, t).to_string())
                        .collect();
                    self.diags.push(Diagnostic::with_args(
                        DiagnosticKind::UnreachableCatch,
                        at,
                        [SmolStr::from(names.join(", "))],
                    ));
                }
            }
            caught_before.extend(alternatives);
        }
    }

    /// Narrow each catch clause's parameter to the checked exception types
    /// `body_thrown` that it can catch and that no earlier catch clause to its
    /// left already catches (JLS §11.2.2, §11.2.3).
    fn narrowed_catch_types(
        &mut self,
        body_thrown: &[TypeId<'db>],
        catches: &[vlie_hir_queries::CatchClause<'db>],
    ) -> Vec<Vec<TypeId<'db>>> {
        let clause_types: Vec<Vec<TypeId<'db>>> = catches
            .iter()
            .map(|c| {
                let at = self.ctx.expr_position(c.body);
                c.exception_types
                    .iter()
                    .filter_map(|tr| catch_typeref_to_tid(self.ctx, tr, at))
                    .collect()
            })
            .collect();
        let db = self.db();
        (0..catches.len())
            .map(|index| {
                let mut narrowed: Vec<TypeId<'db>> = Vec::new();
                for &thrown in body_thrown {
                    for &caught in &clause_types[index] {
                        // The intersection is the narrower type, including
                        // when a broad throws clause reaches a specific catch.
                        let effective = if self.anchors.subtype(db, thrown, caught) {
                            thrown
                        } else if self.anchors.subtype(db, caught, thrown)
                            && self.anchors.is_checked(db, caught)
                        {
                            caught
                        } else {
                            continue;
                        };
                        if !narrowed.contains(&effective)
                            && !clause_types[..index]
                                .iter()
                                .flatten()
                                .any(|&earlier| self.anchors.subtype(db, effective, earlier))
                        {
                            narrowed.push(effective);
                        }
                    }
                }
                narrowed
            })
            .collect()
    }

    /// Computes the checked-exception set the `try` block `root` can throw,
    /// subtracting nested catch handlers and applying JLS §11.2.3 precise
    /// rethrow inside nested catch clauses. The flag is `false` when an unknown
    /// callee or constructor leaves the set incomplete. Results are memoized
    /// per `try` body expression so nested `try` statements stay linear.
    fn collect_thrown(&mut self, root: ExprId<'db>) -> (Vec<TypeId<'db>>, bool) {
        use ThrownTask::*;

        if let Some((thrown, known)) = self.thrown_cache.get(&root) {
            return (thrown.to_vec(), *known);
        }

        let mut state = ThrownState {
            tasks: vec![Visit(HirNode::Expr(root))],
            thrown: Vec::new(),
            known: true,
        };
        while let Some(task) = state.tasks.pop() {
            match task {
                Visit(node) => self.visit_thrown(node, &mut state),
                FinishTryBody {
                    body,
                    start,
                    outer_known,
                    catches,
                    finally,
                } => {
                    let mut body_thrown = state.thrown.split_off(start);
                    dedup_tids(&mut body_thrown);
                    let body_known = state.known;
                    self.thrown_cache
                        .insert(body, (body_thrown.clone().into_boxed_slice(), body_known));
                    self.apply_nested_try_handlers(
                        (body_thrown, body_known),
                        outer_known,
                        catches,
                        finally,
                        &mut state,
                    );
                }
                EnterCatch {
                    body,
                    binding,
                    narrowed,
                } => {
                    self.scope.precise_rethrow.push((binding, narrowed));
                    state.tasks.push(LeaveCatch);
                    state.tasks.push(Visit(HirNode::Expr(body)));
                }
                LeaveCatch => {
                    self.scope.precise_rethrow.pop();
                }
            }
        }
        dedup_tids(&mut state.thrown);
        self.thrown_cache
            .insert(root, (state.thrown.clone().into_boxed_slice(), state.known));
        (state.thrown, state.known)
    }

    /// Adds what `node` itself throws to `state` and schedules its operands.
    fn visit_thrown(&mut self, node: HirNode<'db>, state: &mut ThrownState<'a, 'db>) {
        let hir = &self.ctx.bwsm.body;
        if let HirNode::Expr(expr) = node {
            match &hir.exprs[expr] {
                Expr::Throw(e) => {
                    if let Some(narrowed) = self.precise_rethrow_types(*e) {
                        state.thrown.extend(narrowed);
                    } else if let Some(tid) = self.expr_tid(*e) {
                        if self.anchors.is_checked(self.db(), tid) {
                            state.thrown.push(tid);
                        }
                    } else {
                        state.known = false;
                    }
                }
                Expr::Call { .. } => {
                    let throws = match self.invoked(expr) {
                        Some((owner, idx)) => method_throws(self.ctx, owner, idx, Some(expr)),
                        None => Throws::Unknown,
                    };
                    self.add_checked(throws, state);
                }
                // A `new T(..)` throws its constructor's declared checked
                // exceptions. Resolved when unambiguous (0 or 1 declared
                // constructor); an overloaded or bytecode constructor leaves
                // the set not fully known.
                Expr::New { type_ref, .. } => {
                    let throws = match self.ctx.in_progress.constructor_resolutions.get(&expr) {
                        Some(&(owner, idx)) => method_throws(self.ctx, owner, idx, Some(expr)),
                        None => constructor_throws(self.ctx, type_ref),
                    };
                    self.add_checked(throws, state);
                }
                // An anonymous class's constructor `throws` set is not resolved
                // here, so a `new C(){..}` makes the set not fully known.
                Expr::NewAnonymous { .. } => state.known = false,
                // A lambda body does not throw into this try.
                Expr::Lambda { .. } => return,
                Expr::Try {
                    body,
                    catches,
                    finally,
                    ..
                } => {
                    if let Some((cached_thrown, cached_known)) =
                        self.thrown_cache.get(body).cloned()
                    {
                        self.apply_nested_try_handlers(
                            (cached_thrown.into_vec(), cached_known),
                            state.known,
                            catches,
                            *finally,
                            state,
                        );
                        return;
                    }
                    let outer_known = state.known;
                    state.known = true;
                    state.tasks.push(ThrownTask::FinishTryBody {
                        body: *body,
                        start: state.thrown.len(),
                        outer_known,
                        catches,
                        finally: *finally,
                    });
                    state.tasks.push(ThrownTask::Visit(HirNode::Expr(*body)));
                    return;
                }
                _ => {}
            }
        }

        let first = state.tasks.len();
        each_evaluated_child(hir, node, |child| {
            state.tasks.push(ThrownTask::Visit(child));
        });
        state.tasks[first..].reverse();
    }

    fn add_checked(&mut self, throws: Throws<'db>, state: &mut ThrownState<'a, 'db>) {
        let Throws::Known(tids) = throws else {
            state.known = false;
            return;
        };
        for tid in tids {
            if self.anchors.is_checked(self.db(), tid) {
                state.thrown.push(tid);
            }
        }
    }

    /// A nested `try` throws what its block throws that none of its catches
    /// catches, and what its catches and `finally` throw (JLS 11.2.2).
    fn apply_nested_try_handlers(
        &mut self,
        (body_thrown, body_known): (Vec<TypeId<'db>>, bool),
        outer_known: bool,
        catches: &'a [CatchClause<'db>],
        finally: Option<ExprId<'db>>,
        state: &mut ThrownState<'a, 'db>,
    ) {
        state.known = outer_known && body_known;
        let ctx: &InferenceContext<'db> = self.ctx;
        let caught: Option<Vec<TypeId<'db>>> = catches
            .iter()
            .flat_map(|c| {
                let at = ctx.expr_position(c.body);
                c.exception_types
                    .iter()
                    .map(move |tr| catch_typeref_to_tid(ctx, tr, at))
            })
            .collect();
        let narrowed_clauses = self.narrowed_catch_types(&body_thrown, catches);
        match caught {
            Some(caught) => {
                let db = self.db();
                state.thrown.extend(
                    body_thrown
                        .into_iter()
                        .filter(|&t| !caught.iter().any(|&c| self.anchors.subtype(db, t, c))),
                );
            }
            None => {
                // An unresolved catch clause may absorb any exception from the
                // try body, so what escapes is incomplete.
                state.known = false;
            }
        }
        if let Some(finally) = finally {
            state.tasks.push(ThrownTask::Visit(HirNode::Expr(finally)));
        }
        for (c, narrowed) in catches.iter().zip(narrowed_clauses).rev() {
            state.tasks.push(ThrownTask::EnterCatch {
                body: c.body,
                binding: c.binding,
                narrowed,
            });
        }
    }
}

/// Invokes `f` for each child of `node` that takes part in exception flow, in
/// source order. Callers handle `try` and lambdas themselves.
fn each_evaluated_child<'db>(
    body: &vlie_hir_queries::Body<'db>,
    node: HirNode<'db>,
    mut f: impl FnMut(HirNode<'db>),
) {
    let HirNode::Expr(expr) = node else {
        return each_child(body, node, f);
    };
    match &body.exprs[expr] {
        // Java case labels are constants or patterns: only the selector,
        // guards, and arm bodies count.
        Expr::Match {
            scrutinee, arms, ..
        } => {
            f(HirNode::Expr(*scrutinee));
            for arm in arms.iter() {
                if let Some(guard) = arm.guard {
                    f(HirNode::Expr(guard));
                }
                f(HirNode::Expr(arm.body));
            }
        }
        // Only the evaluated operand counts.
        Expr::TypeCheck { expr, .. } | Expr::Annotated { expr, .. } => f(HirNode::Expr(*expr)),
        Expr::ClassRef(_) => {}
        _ => each_child(body, node, f),
    }
}
