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

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language};
use vlie_def::{MemberItem, TypeRef};
use vlie_hir::{BindingId, CatchClause, Expr, ExprId, HirNode, Stmt, each_child};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::SubtypeChecker;
use crate::context::{InferenceContext, resolve_type_ref_impl, resolve_type_ref_with_owner};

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
        [vlie_def::Name::new("java"), vlie_def::Name::new("lang")],
        vlie_def::Name::new(name),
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
    let picked = vlie_resolve::ResolvedName::Member {
        owner,
        member_index,
    };
    if chosen.is_empty() || !super::overload::is_abstract_member(ctx, &picked) {
        return Throws::Known(chosen);
    }
    let Some(InferTy::Resolved(receiver_ty)) = ctx.in_progress.expr_tys.get(*receiver) else {
        return Throws::Known(chosen);
    };
    let classes: Vec<TypeId<'db>> = match receiver_ty.kind(db) {
        TypeKind::TypeParam { owner, index } => {
            super::call::type_param_member_bounds(ctx, *owner, *index)
        }
        _ => crate::declared_bounds::applied_bound_parts(db, *receiver_ty),
    }
    .into_iter()
    .filter_map(|t| base_tid(db, t))
    .collect();
    let erased = |class: TypeId<'db>, o: TypeId<'db>, i: u32| {
        crate::member_parameters::erased_parameter_names(db, ctx.view, class, o, i)
    };
    let Some(signature) = classes.iter().find_map(|&c| erased(c, owner, member_index)) else {
        return Throws::Known(chosen);
    };
    let mut others: Vec<(TypeId<'db>, u32)> = Vec::new();
    for &class in &classes {
        for found in
            vlie_resolve::members_over_type_closure(db, class, method_name, ctx.func.file(db))
        {
            let vlie_resolve::ResolvedName::Member {
                owner: o,
                member_index: i,
            } = found
            else {
                continue;
            };
            if (o, i) != (owner, member_index)
                && !others.contains(&(o, i))
                && super::overload::is_abstract_member(ctx, &found)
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
    let (throws, method_params, method_name, declaring_fim): (
        Vec<TypeRef>,
        Vec<SmolStr>,
        SmolStr,
        Option<std::sync::Arc<vlie_resolve::FileImportMap<'db>>>,
    ) = match owner.origin(db) {
        DeclOrigin::Source(file) => {
            let Some(sf) = db.lookup_file(file) else {
                return Throws::Unknown;
            };
            let tree = ctx.declarations(sf);
            let fqn = owner.fqn(db);
            let Some(cls) = vlie_def::locate_class_path(tree, &fqn.class_path)
                .and_then(|loc| vlie_def::navigate_class_item(tree, &loc))
            else {
                return Throws::Unknown;
            };
            let member = cls.members.get(member_index as usize);
            let (throws, params) = match member {
                Some(MemberItem::Method(m)) => (&m.throws, &m.type_params),
                Some(MemberItem::Constructor(c)) => (&c.throws, &c.type_params),
                _ => return Throws::Unknown,
            };
            let Some(name) = member.and_then(vlie_def::MemberItem::type_param_owner_name) else {
                return Throws::Unknown;
            };
            (
                throws.to_vec(),
                params
                    .iter()
                    .map(|tp| SmolStr::new(tp.name.as_str()))
                    .collect(),
                SmolStr::new(name),
                Some(vlie_resolve::file_import_map(db, sf)),
            )
        }
        DeclOrigin::Bytecode => {
            let decl = ctx.type_decl(owner);
            let Some(throws) = decl.member_throws(db, member_index) else {
                return Throws::Unknown;
            };
            let Some(member) = decl.member(db, member_index) else {
                return Throws::Unknown;
            };
            let params = decl
                .member_generic_signature(db, member_index)
                .map(|(params, _)| {
                    params
                        .iter()
                        .map(|tp| SmolStr::new(tp.name.as_str()))
                        .collect()
                })
                .unwrap_or_default();
            // A class file names every class by its binary name, so the
            // caller's import map resolves it as well as any.
            (
                throws.to_vec(),
                params,
                SmolStr::new(member.name.as_str()),
                None,
            )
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
    let tp_owner =
        vlie_def::method_type_param_owner(db, ctx.file, owner, member_index, &method_name);
    let solved = call
        .and_then(|c| ctx.in_progress.method_type_args.get(&c))
        .filter(|(o, _)| *o == tp_owner)
        .map(|(_, args)| args.as_slice());
    let class_args = call.and_then(|c| invocation_class_args(ctx, c, owner));
    resolve_all(throws.iter().map(|tr| {
        let ty = crate::context::resolve_type_ref_with_type_params(
            db,
            fim,
            tr,
            &method_names,
            tp_owner,
            Some((class_names.as_slice(), owner)),
        );
        let ty = crate::context::canonicalize_type_in_view(db, ctx.view, ty);
        let ty = match solved {
            Some(args) => super::call::substitute_type_params(ctx, tp_owner, ty, args),
            None => ty,
        };
        let ty = match &class_args {
            Some(args) => super::call::substitute_type_params(ctx, owner, ty, args),
            None => ty,
        };
        base_tid(db, ty)
    }))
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
    if vlie_hir::class_type_params(ctx.db, ctx.view, owner).is_empty() {
        return None;
    }
    // A `? super X` argument captures to a variable whose upper bound, and so
    // what a `throws` of it throws, is the declared bound and not `X`; this
    // reading gives `X`, so such a receiver leaves the variable unknown.
    let seen_from = |expr: ExprId<'db>| match ctx.in_progress.expr_tys.get(expr) {
        Some(InferTy::Resolved(t))
            if !matches!(t.kind(ctx.db), TypeKind::Applied { args, .. }
                if args.iter().any(|a| matches!(a, vlie_types::TypeArg::Contravariant(_)))) =>
        {
            super::resolve::owner_args_seen_from(ctx, *t, owner)
        }
        _ => None,
    };
    let args = match &ctx.bwsm.body.exprs[call] {
        Expr::Call {
            receiver: Some(r), ..
        } => seen_from(*r)?,
        Expr::Call { receiver: None, .. } => {
            super::resolve::implicit_self_type_args_for_owner(ctx, owner)?
        }
        Expr::New { .. } => seen_from(call)?,
        _ => return None,
    };
    (!args.is_empty()).then_some(args)
}

/// The checked exceptions a lambda or method-reference argument can throw
/// (JLS 18.2.5): what escapes a lambda's body, or the referenced method's
/// `throws`. `None` for any other argument, outside Java, and for a lambda
/// whose body isn't typed yet or whose thrown exceptions can't be read.
pub(super) fn callback_thrown<'db>(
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
            let mut walker = Walker::new(ctx, anchors, Vec::new(), true);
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
fn applied<'db>(db: &'db dyn vlie_salsa::Db, tid: TypeId<'db>) -> Type<'db> {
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
            super::resolve::enclosing_owner_type_id(ctx),
        ),
    )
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
            let mut ctors = members
                .iter()
                .filter(|m| matches!(m.kind, vlie_def::MemberDeclKind::Constructor { .. }));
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
    let Some(loc) = vlie_def::locate_class_path(tree, &fqn.class_path) else {
        return Throws::Unknown;
    };
    let Some(cls) = vlie_def::navigate_class_item(tree, &loc) else {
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
    let cls = vlie_def::navigate_class_item(tree, ctx.func.item_loc(ctx.db)?)?;
    let member = ctx
        .func
        .member(ctx.db)
        .and_then(|index| cls.members.get(index as usize));
    let throws: &[TypeRef] = match member {
        Some(MemberItem::Method(m)) => &m.throws,
        Some(MemberItem::Constructor(c)) => &c.throws,
        Some(MemberItem::Initializer(i)) if !i.is_static => {
            return Some(instance_initializer_throws(ctx, cls));
        }
        Some(MemberItem::Field(f)) if !f.modifiers.contains(vlie_def::Modifiers::STATIC) => {
            return Some(instance_initializer_throws(ctx, cls));
        }
        // A static initializer or a static field's initializer may throw no
        // checked exception (JLS 11.2.3).
        _ => return Some(Vec::new()),
    };
    Some(
        throws
            .iter()
            .filter_map(|tr| typeref_to_tid(ctx, tr))
            .collect(),
    )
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
    step: vlie_hir::InnerStep,
) -> Option<Vec<TypeId<'db>>> {
    // A default constructor declares no `throws` (JLS 8.8.9), so whatever
    // its `super()` call throws is reported.
    if step.member == vlie_hir::InnerMember::DefaultConstructor {
        return Some(Vec::new());
    }
    if matches!(step.member, vlie_hir::InnerMember::Method(_)) {
        let throws = match vlie_hir::inner_member_item(ctx.db, ctx.func)? {
            vlie_def::MemberItem::Method(method) => method.throws,
            vlie_def::MemberItem::Constructor(constructor) => constructor.throws,
            _ => return None,
        };
        return throws.iter().map(|tr| typeref_to_tid(ctx, tr)).collect();
    }
    if vlie_hir::is_static_inner_member(ctx.db, ctx.func) {
        return Some(Vec::new());
    }
    let creator = vlie_hir::declaring_function(ctx.db, ctx.func);
    match step.class {
        vlie_hir::InnerClass::Anonymous(anon_index) => crate::inference_cyclic(ctx.db, creator)
            .anonymous_creation_throws(anon_index)
            .flatten()
            .map(|slice| slice.to_vec()),
        vlie_hir::InnerClass::Local(local_index) => {
            let body = &vlie_hir::function_body(ctx.db, creator).body;
            let class = vlie_hir::local_class_type_id(ctx.db, body, creator, local_index)?;
            let item = vlie_hir::local_class_item(ctx.db, class)?;
            Some(instance_initializer_throws(ctx, &item))
        }
    }
}

/// What an instance initializer or instance field initializer of a named
/// class may throw: a checked exception every constructor declares, and
/// nothing when the class declares no constructor (JLS 11.2.3). Exception
/// classes form a tree, so a type is covered by every constructor exactly
/// when each declares it or a supertype of it, and the covered types are the
/// declared types each constructor covers.
fn instance_initializer_throws<'db>(
    ctx: &InferenceContext<'db>,
    cls: &vlie_def::ClassItem,
) -> Vec<TypeId<'db>> {
    let constructors: Vec<Vec<TypeId<'db>>> = cls
        .members
        .iter()
        .filter_map(|m| match m {
            MemberItem::Constructor(c) => Some(
                c.throws
                    .iter()
                    .filter_map(|tr| typeref_to_tid(ctx, tr))
                    .collect(),
            ),
            _ => None,
        })
        .collect();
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
    covered
}

pub(crate) fn check_exceptions(ctx: &mut InferenceContext<'_>) {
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
    if let Some(sneaky) = super::processor_facts::sneaky_throws(ctx) {
        declared.extend(sneaky);
    }

    let mut walker = Walker::new(ctx, anchors, declared, false);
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
            let types = c
                .exception_types
                .iter()
                .map(|tr| typeref_to_tid(ctx, tr))
                .collect::<Option<Vec<_>>>()?;
            Some((c.body, types))
        })
        .collect();
    let mut found = Vec::new();
    for (body, types) in clauses {
        let Some(site) = ctx.java_sites().catch_clauses.get(&body) else {
            continue;
        };
        let ranges = &site.alternatives;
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

/// Handlers, declared throws, and catch bindings belong to one method or lambda.
#[derive(Default)]
struct ExceptionScope<'db> {
    /// The checked exceptions the body may throw: the enclosing method's
    /// `throws`, or a lambda's function type's (JLS 11.2.3). `None` when a
    /// lambda's function type can't be read, which reports none.
    declared: Option<Vec<TypeId<'db>>>,
    /// Stack of active `catch` handler type-sets, innermost last.
    handlers: Vec<Vec<TypeId<'db>>>,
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

struct Walker<'a, 'db> {
    ctx: &'a InferenceContext<'db>,
    anchors: Anchors<'db>,
    scope: ExceptionScope<'db>,
    /// Collect what escapes the body into `escapes` instead of reporting it.
    collect: bool,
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
    ) -> Self {
        Self {
            ctx,
            anchors,
            scope: ExceptionScope {
                declared: Some(declared),
                ..ExceptionScope::default()
            },
            collect,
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
            let hit = self.scope.handlers[i]
                .iter()
                .any(|&c| self.anchors.subtype(db, tid, c));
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
        binding: vlie_hir::BindingId<'db>,
        thrown: &[TypeId<'db>],
    ) {
        let kind = DiagnosticKind::TryResourceCloseMayBeInterrupted;
        let db = self.db();
        if !self.ctx.check_enabled(kind) {
            return;
        }
        vlie_common::counters::record_check(kind);
        let Some(InferTy::Resolved(ty)) = self.ctx.binding_types.get(&binding).cloned() else {
            return;
        };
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
        if let Some(name) = self.ctx.bwsm.source_map.binding_name_range(binding) {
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
        let diagnostic = if vlie_hir::is_default_constructor(self.db(), self.ctx.func) {
            // The class the constructor belongs to, a local one included.
            let class_name = match super::resolve::enclosing_class_type(self.ctx).kind(self.db()) {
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
        let binding = crate::refinements::resolve_local(e, &self.ctx.bwsm.body, self.ctx.scopes())?;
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
                Expr::New { args, .. } | Expr::NewAnonymous { args, .. } => {
                    tasks.extend(args.iter().rev().map(|&arg| Visit(HirNode::Expr(arg))));
                    tasks.push(CheckCreation(expr));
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
                Expr::Match {
                    scrutinee, arms, ..
                } => {
                    // Java case labels are constants or patterns. The checked
                    // pass walks the selector, guards, and arm bodies.
                    for arm in arms.iter().rev() {
                        tasks.push(Visit(HirNode::Expr(arm.body)));
                        if let Some(guard) = arm.guard {
                            tasks.push(Visit(HirNode::Expr(guard)));
                        }
                    }
                    tasks.push(Visit(HirNode::Expr(*scrutinee)));
                    return;
                }
                // Only the evaluated operand participates in exception flow.
                Expr::TypeCheck { expr, .. } | Expr::Annotated { expr, .. } => {
                    tasks.push(Visit(HirNode::Expr(*expr)));
                    return;
                }
                Expr::ClassRef(_) => return,
                _ => {}
            }
        }

        let first = tasks.len();
        each_child(hir, node, |child| tasks.push(Visit(child)));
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
        if let Some(&vlie_hir::ResourceClose::Declared(binding)) =
            self.ctx.bwsm.source_map.resource_closes.get(&expr)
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
            let allowed = self.scope.declared.as_ref().map(|declared| {
                declared
                    .iter()
                    .chain(self.scope.handlers.iter().flatten())
                    .copied()
                    .collect()
            });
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
        let caught = catches
            .iter()
            .flat_map(|c| c.exception_types.iter())
            .filter_map(|tr| typeref_to_tid(self.ctx, tr))
            .collect();

        // J23003 includes implicit resource closes: they are invocations in
        // the finally block of a synthesized try nested inside this body.
        self.check_never_thrown(body, catches);

        // Precise rethrow uses all the known thrown types even when some
        // callees are unresolved. Using a catch's broad declared type when
        // the thrown set is incomplete would over-report.
        let mut thrown = Vec::new();
        let mut fully_known = true;
        self.collect_thrown(body, &mut thrown, &mut fully_known);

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
            .and_then(|t| super::func::function_type(t, self.ctx))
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
    /// provably cannot throw, but only when the body's thrown set is fully known.
    fn check_never_thrown(&mut self, body: ExprId<'db>, catches: &[vlie_hir::CatchClause<'db>]) {
        let mut thrown: Vec<TypeId<'db>> = Vec::new();
        let mut fully_known = true;
        self.collect_thrown(body, &mut thrown, &mut fully_known);
        if !fully_known {
            return;
        }
        let db = self.db();
        for c in catches {
            // Multi-catch alternatives are a warning, not this error — skip.
            if c.exception_types.len() != 1 {
                continue;
            }
            let Some(caught) = typeref_to_tid(self.ctx, &c.exception_types[0]) else {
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
        self.check_unreachable_catch(&thrown, catches);
    }

    /// The `catch (T e)` header of the clause whose block is `body`, which a
    /// clause error covers because javac reports it at `catch` (ADR-0531).
    fn catch_header(&self, body: ExprId<'db>) -> Option<rowan::TextRange> {
        self.ctx.java_sites().catch_clauses.get(&body)?.header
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
        catches: &[vlie_hir::CatchClause<'db>],
    ) {
        let db = self.db();
        if !self.ctx.check_enabled(DiagnosticKind::UnreachableCatch) {
            return;
        }
        vlie_common::counters::record_check(DiagnosticKind::UnreachableCatch);
        let exception = resolve_fqn(self.ctx, "Exception");
        let mut caught_before: Vec<TypeId<'db>> = Vec::new();
        for c in catches {
            let alternatives: Vec<TypeId<'db>> = c
                .exception_types
                .iter()
                .filter_map(|tr| typeref_to_tid(self.ctx, tr))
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
                    && let Some(&at) = self.ctx.bwsm.source_map.catch_keywords.get(&c.binding)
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
        catches: &[vlie_hir::CatchClause<'db>],
    ) -> Vec<Vec<TypeId<'db>>> {
        let clause_types: Vec<Vec<TypeId<'db>>> = catches
            .iter()
            .map(|c| {
                c.exception_types
                    .iter()
                    .filter_map(|tr| typeref_to_tid(self.ctx, tr))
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

    /// Compute the checked-exception set a body can throw, subtracting nested
    /// catch handlers and applying JLS §11.2.3 precise rethrow inside nested
    /// catch clauses. Any unknown callee or `new` clears `known`.
    fn collect_thrown(&mut self, expr: ExprId<'db>, out: &mut Vec<TypeId<'db>>, known: &mut bool) {
        match &self.ctx.bwsm.body.exprs[expr] {
            Expr::Throw(e) => {
                let e = *e;
                if let Some(narrowed) = self.precise_rethrow_types(e) {
                    out.extend(narrowed);
                } else if let Some(tid) = self.expr_tid(e) {
                    if self.anchors.is_checked(self.db(), tid) {
                        out.push(tid);
                    }
                } else {
                    *known = false;
                }
                self.collect_thrown(e, out, known);
            }
            Expr::Call {
                receiver,
                args,
                outer,
                ..
            } => {
                let (receiver, args, outer) = (*receiver, args.clone(), *outer);
                match self.invoked(expr) {
                    Some((owner, idx)) => match method_throws(self.ctx, owner, idx, Some(expr)) {
                        Throws::Known(tids) => {
                            for tid in tids {
                                if self.anchors.is_checked(self.db(), tid) {
                                    out.push(tid);
                                }
                            }
                        }
                        Throws::Unknown => *known = false,
                    },
                    None => *known = false,
                }
                if let Some(o) = outer {
                    self.collect_thrown(o, out, known);
                }
                if let Some(r) = receiver {
                    self.collect_thrown(r, out, known);
                }
                for a in args.iter() {
                    self.collect_thrown(*a, out, known);
                }
            }
            // A `new T(..)` throws its constructor's declared checked exceptions.
            // Resolved when unambiguous (0 or 1 declared constructor); an
            // overloaded or bytecode constructor leaves the set not fully known.
            Expr::New { type_ref, args, .. } => {
                let type_ref = type_ref.clone();
                let args = args.clone();
                let throws = match self.ctx.in_progress.constructor_resolutions.get(&expr) {
                    Some(&(owner, idx)) => method_throws(self.ctx, owner, idx, Some(expr)),
                    None => constructor_throws(self.ctx, &type_ref),
                };
                match throws {
                    Throws::Known(tids) => {
                        for tid in tids {
                            if self.anchors.is_checked(self.db(), tid) {
                                out.push(tid);
                            }
                        }
                    }
                    Throws::Unknown => *known = false,
                }
                for a in args.iter() {
                    self.collect_thrown(*a, out, known);
                }
            }
            // An anonymous class's constructor `throws` set is not resolved here,
            // so a `new C(){..}` in the try body makes the set not fully known.
            Expr::NewAnonymous { args, .. } => {
                *known = false;
                let args = args.clone();
                for a in args.iter() {
                    self.collect_thrown(*a, out, known);
                }
            }
            // A lambda body does not throw into this try.
            Expr::Lambda { .. } => {}
            // A nested try throws what its body throws that none of its catches
            // catches, and what its catches and finally throw (JLS 11.2.2).
            Expr::Try {
                body,
                catches,
                finally,
                ..
            } => {
                let (body, catches, finally) = (*body, catches.clone(), *finally);
                let caught: Vec<TypeId<'db>> = catches
                    .iter()
                    .flat_map(|c| c.exception_types.iter())
                    .filter_map(|tr| typeref_to_tid(self.ctx, tr))
                    .collect();
                let mut thrown = Vec::new();
                self.collect_thrown(body, &mut thrown, known);
                let narrowed_clauses = self.narrowed_catch_types(&thrown, &catches);
                let db = self.db();
                out.extend(
                    thrown
                        .into_iter()
                        .filter(|&t| !caught.iter().any(|&c| self.anchors.subtype(db, t, c))),
                );
                for (c, narrowed) in catches.iter().zip(narrowed_clauses) {
                    self.scope.precise_rethrow.push((c.binding, narrowed));
                    self.collect_thrown(c.body, out, known);
                    self.scope.precise_rethrow.pop();
                }
                if let Some(f) = finally {
                    self.collect_thrown(f, out, known);
                }
            }
            other => {
                let mut children = smallvec::SmallVec::<[ExprId<'db>; 4]>::new();
                push_children(&self.ctx.bwsm.body, other.clone(), &mut children);
                for c in children {
                    self.collect_thrown(c, out, known);
                }
            }
        }
    }
}

/// Push every child `ExprId` of `node` (a non-special-cased variant) onto `out`.
fn push_children<'db>(
    body: &vlie_hir::Body<'db>,
    node: Expr<'db>,
    out: &mut smallvec::SmallVec<[ExprId<'db>; 4]>,
) {
    match node {
        Expr::Missing
        | Expr::Literal(_)
        | Expr::LocalRef(_)
        | Expr::Path(_)
        | Expr::This { .. }
        | Expr::Super { .. }
        | Expr::ClassLiteral(_)
        | Expr::ClassRef(_)
        | Expr::Foreign(_)
        | Expr::Continue { .. }
        | Expr::MethodRef { receiver: None, .. } => {}
        Expr::MethodRef {
            receiver: Some(e), ..
        }
        | Expr::FieldAccess { receiver: e, .. }
        | Expr::UnaryOp { expr: e, .. }
        | Expr::Cast { expr: e, .. }
        | Expr::TypeCheck { expr: e, .. }
        | Expr::NotNullAssert(e)
        | Expr::SuspendPoint(e)
        | Expr::Dynamic(e)
        | Expr::Opaque { expr: e, .. }
        | Expr::Spread(e)
        | Expr::Yield { value: e }
        | Expr::Throw(e)
        | Expr::PreIncrement { target: e }
        | Expr::PreDecrement { target: e }
        | Expr::PostIncrement { target: e }
        | Expr::PostDecrement { target: e }
        | Expr::WhenIn { container: e, .. }
        | Expr::Annotated { expr: e, .. } => out.push(e),
        Expr::Break { value, .. } => out.extend(value),
        Expr::Return { value, .. } => out.extend(value),
        Expr::BinaryOp { lhs, rhs, .. }
        | Expr::Assign {
            target: lhs,
            value: rhs,
        }
        | Expr::CompoundAssign {
            target: lhs,
            value: rhs,
            ..
        }
        | Expr::SafeCall {
            receiver: lhs,
            call: rhs,
        }
        | Expr::Elvis {
            expr: lhs,
            fallback: rhs,
        }
        | Expr::Synchronized {
            lock: lhs,
            body: rhs,
        }
        | Expr::Index {
            base: lhs,
            index: rhs,
        } => {
            out.push(lhs);
            out.push(rhs);
        }
        Expr::Call {
            receiver,
            args,
            outer,
            ..
        } => {
            out.extend(outer);
            out.extend(receiver);
            out.extend(args.iter().copied());
        }
        Expr::New { args, .. } | Expr::NewAnonymous { args, .. } => {
            out.extend(args.iter().copied());
        }
        Expr::ArrayNew {
            dimensions,
            initializer,
            ..
        } => out.extend(dimensions.iter().chain(initializer.iter()).copied()),
        Expr::ArrayInit { elements, .. } => out.extend(elements.iter().copied()),
        Expr::StringConcat(parts) => out.extend(parts.iter().copied()),
        Expr::If {
            condition,
            then_branch,
            else_branch,
        } => {
            out.push(condition);
            out.push(then_branch);
            out.extend(else_branch);
        }
        Expr::Loop { body: b, step, .. } => {
            out.push(b);
            out.extend(step);
        }
        Expr::Assert { condition, message } => {
            out.push(condition);
            out.extend(message);
        }
        Expr::ForEach { source, .. } => out.push(source),
        Expr::Block { stmts, tail, .. } => {
            for s in stmts.iter() {
                match &body.stmts[*s] {
                    Stmt::Let {
                        initializer,
                        delegate,
                        ..
                    } => {
                        out.extend(*initializer);
                        out.extend(*delegate);
                    }
                    Stmt::Expr(e) => out.push(*e),
                }
            }
            out.extend(tail);
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            out.push(scrutinee);
            for arm in arms.iter() {
                out.extend(arm.guard);
                out.push(arm.body);
            }
        }
        // Special-cased by the caller; never reached here.
        Expr::Try { .. } | Expr::Lambda { .. } => {}
    }
}
