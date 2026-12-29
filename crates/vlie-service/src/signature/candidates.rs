// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The functions and constructors a call can mean, once the bodies around it
//! are inferred.

use rowan::TextRange;
use vlie_common::Language;
use vlie_def::{MemberDeclKind, TypeRef};
use vlie_hir::{Body, DefKind, Expr, ExprId, FunctionLoc, InferenceResult, MemberId};
use vlie_salsa::{Db, TypeId};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::access::Access;
use crate::implementation::{all_supertypes, class_of};
use crate::navigation::type_decl;

use super::call_parameters;
use super::instantiate::Instantiation;
use super::top_level::{extensions_in_scope, functions_in_scope, functions_of_package};

/// What a call means.
pub(crate) enum Call<'db> {
    /// A call to an explicitly declared member.
    Members(MemberCall<'db>),
    /// A Kotlin class's implicit default constructor.
    DefaultConstructor(TypeId<'db>),
}

/// A member call and its alternatives in scope.
pub(crate) struct MemberCall<'db> {
    /// The method or constructor it is resolved to.
    pub(crate) resolved: Option<MemberId<'db>>,
    /// Every one it could be.
    pub(crate) overloads: Vec<MemberId<'db>>,
    /// The body that writes the call, and the call in it.
    pub(crate) site: (FunctionLoc<'db>, ExprId<'db>),
    /// What it says about their type parameters.
    pub(super) instantiation: Instantiation<'db>,
}

/// The method or constructor at the call site and the alternatives in scope.
pub(crate) fn call_resolution<'db>(access: &Access<'db>, range: TextRange) -> Option<Call<'db>> {
    let db = access.db;
    let file = access.file;
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        let body_base = vlie_hir::body_base_offset(db, func);
        let Some((_, &expr)) = body
            .source_map
            .expr_sources()
            .find(|(p, _)| p.file_range(body_base) == range)
        else {
            continue;
        };
        let inference = vlie_infer::inference(db, func);
        // `a?.f()` wraps the call it makes.
        let (expr, safe) = match body.body.exprs[expr] {
            Expr::SafeCall { call, .. } => (call, true),
            _ => (expr, false),
        };
        // `r.callback(1)` calls the value of a Java getter's property, and
        // the getter it resolves to doesn't take the arguments (REQ-9917).
        if inference.calls_java_property(expr) {
            return None;
        }
        let data = &body.body.exprs[expr];
        let resolved = call_member(&inference, expr);
        let mut instantiation = Instantiation {
            call: Some((file, expr)),
            inference: Some(inference.clone()),
            ..Instantiation::default()
        };
        match data {
            Expr::Call {
                receiver,
                method_name,
                type_args,
                args,
                ..
            } => {
                instantiation.written = type_args.clone();
                if let Some(DefKind::Type(owner)) =
                    inference.path_resolutions.get(expr).map(|def| def.kind)
                {
                    return Some(Call::DefaultConstructor(owner));
                }
                // Constructor signatures use the created type for class arguments.
                let created = inference.expr_types.get(expr);
                let constructor = inference
                    .constructor_resolution(expr)
                    .and_then(|def| match def.kind {
                        DefKind::Constructor(member) => Some(member.owner),
                        _ => None,
                    });
                // An unfinished bare Kotlin constructor call can still list overloads.
                let constructor = constructor.or_else(|| {
                    if resolved.is_some() || !file.language(db).is_kotlin() || receiver.is_some() {
                        return None;
                    }
                    let owner = class_of(db, created?)?;
                    (owner.fqn_ref(db).class_path.last() == Some(method_name)).then_some(owner)
                });
                if let Some(owner) = constructor {
                    instantiation.receiver = created;
                    return Some(Call::Members(MemberCall {
                        resolved,
                        overloads: constructors(access, owner),
                        site: (func, expr),
                        instantiation,
                    }));
                }
                let site = CallSite {
                    access,
                    body: &body.body,
                    inference: &inference,
                    func,
                    expr,
                    receiver: *receiver,
                    safe,
                    name: method_name,
                    args,
                };
                return Some(site.call(resolved, instantiation));
            }
            // A creation inference couldn't resolve, such as one still being
            // typed, lists the created class's constructors.
            Expr::New { type_args, .. } | Expr::NewAnonymous { type_args, .. } => {
                instantiation.written = type_args.clone();
                let mut created = inference.expr_types.get(expr)?;
                if matches!(data, Expr::NewAnonymous { .. }) {
                    created = vlie_infer::parameterized_supertypes(db, access.view, created)
                        .first()
                        .copied()?;
                }
                instantiation.receiver = Some(created);
            }
            // Such as a Kotlin `this(...)` delegation.
            _ => instantiation.receiver = inference.expr_types.get(expr),
        }
        let overloads = match resolved {
            Some(member) => overloads(access, member, None),
            None => {
                let TypeKind::Applied { base, .. } = instantiation.receiver?.kind(db) else {
                    return None;
                };
                constructors(access, *base)
            }
        };
        return Some(Call::Members(MemberCall {
            resolved,
            overloads,
            site: (func, expr),
            instantiation,
        }));
    }
    None
}

/// The callable declaration that inference resolved at `expr`.
pub(crate) fn call_member<'db>(
    inference: &InferenceResult<'db>,
    expr: ExprId<'db>,
) -> Option<MemberId<'db>> {
    let resolved = inference
        .call_resolutions
        .get(expr)
        .or_else(|| inference.constructor_resolution(expr))?;
    match resolved.kind {
        DefKind::Function(m) | DefKind::Constructor(m) => Some(m),
        _ => None,
    }
}

/// The class a Kotlin call of `name` would construct.
fn constructed<'db>(access: &Access<'db>, name: &str) -> Option<TypeId<'db>> {
    let db = access.db;
    let path: Vec<smol_str::SmolStr> = access
        .classes
        .first()
        .map(|class| class.fqn(db).class_path.to_vec())
        .unwrap_or_default();
    vlie_resolve::resolve_type_ref_to_id_in_class_scope(
        db,
        &vlie_resolve::file_import_map(db, access.file),
        &TypeRef::named([], vlie_def::Name::new(name)),
        &path,
    )
}

/// The constructors `owner` declares.
fn constructors<'db>(access: &Access<'db>, owner: TypeId<'db>) -> Vec<MemberId<'db>> {
    let db = access.db;
    type_decl(db, access.view, owner)
        .members(db)
        .iter()
        .filter(|m| {
            matches!(m.kind, MemberDeclKind::Constructor { .. }) && access.member(owner, owner, m)
        })
        .map(|m| MemberId::new(owner, m.member_index))
        .collect()
}

/// A method call as the functions it can mean are looked up for it.
struct CallSite<'a, 'db> {
    access: &'a Access<'db>,
    body: &'a Body<'db>,
    inference: &'a InferenceResult<'db>,
    /// The function whose body the call is in.
    func: FunctionLoc<'db>,
    expr: ExprId<'db>,
    /// What the call is written on.
    receiver: Option<ExprId<'db>>,
    /// Whether it is written `x?.f()`.
    safe: bool,
    /// The name it writes, which an import alias can make another than the
    /// callee's own.
    name: &'a str,
    args: &'a [ExprId<'db>],
}

impl<'db> CallSite<'_, 'db> {
    /// The overloads of the call, `resolved` the one inference chose.
    fn call(&self, resolved: Option<MemberId<'db>>, mut told: Instantiation<'db>) -> Call<'db> {
        let access = self.access;
        let db = access.db;
        let kotlin = access.file.language(db) != Language::Java;
        let value = self.value();
        // A Java type name before the dot takes static methods only.
        let named = (self.receiver)
            .and_then(|id| self.inference.named_type(id))
            .filter(|_| !kotlin);
        let receiver = match named {
            Some(class) => Some(applied(db, class, Vec::new())),
            None => value,
        };
        // To Kotlin a file's facade is no class: its members are the
        // package's.
        let top_level = |m: MemberId<'db>| {
            kotlin && type_decl(db, access.view, m.owner).is_kotlin_file_facade(db)
        };
        let mut overloads = match resolved.filter(|&m| !top_level(m)) {
            Some(member) => overloads(access, member, receiver),
            None => self.methods(receiver, kotlin),
        };
        if named.is_some() {
            overloads.retain(|&m| is_static(access, m));
        }
        if kotlin && !resolved.is_some_and(|m| is_constructor(access, m)) {
            self.add_top_level(value, &mut overloads, &mut told);
            // A call on an implicit receiver has a callee the lookup misses.
            // On a value the lookup knows which extensions take it, where
            // inference gives a call with an error the closest one.
            if value.is_none_or(|ty| ty.has_error(db))
                && let Some(member) = resolved.filter(|&m| top_level(m))
                && !overloads.contains(&member)
            {
                overloads.insert(0, member);
            }
        }
        // A Kotlin constructor call that doesn't resolve yet, such as one
        // missing arguments, is a call of the class of its name.
        if kotlin && self.receiver.is_none() && resolved.is_none() && overloads.is_empty() {
            overloads = constructed(access, self.name)
                .map_or_else(Vec::new, |class| constructors(access, class));
        }
        told.receiver = value.or_else(|| implicit_receiver(access, *overloads.first()?));
        Call::Members(MemberCall {
            resolved: resolved.or_else(|| self.closest(&overloads).filter(|_| kotlin)),
            overloads,
            site: (self.func, self.expr),
            instantiation: told,
        })
    }

    /// The type of the value the call is made on.
    fn value(&self) -> Option<Type<'db>> {
        let ty = self.inference.expr_types.get(self.receiver?)?;
        // `x?.f()` calls `f` on the value `x` has where it isn't null.
        Some(if self.safe {
            let db = self.access.db;
            Type::new(db, ty.kind(db).clone(), Nullability::NotNull)
        } else {
            ty
        })
    }

    /// The methods of the call's name, for one inference resolves to none, as
    /// while its arguments are still being typed: those of the receiver's
    /// class, or without a receiver of the classes around the call. In Java
    /// the innermost class with a method of the name hides the others.
    fn methods(&self, receiver: Option<Type<'db>>, kotlin: bool) -> Vec<MemberId<'db>> {
        let access = self.access;
        let classes = match self.receiver {
            Some(_) => (receiver.and_then(|ty| receiver_class(access, ty)))
                .into_iter()
                .collect(),
            None => access.classes.clone(),
        };
        let mut out = Vec::new();
        for class in classes {
            methods(access, class, self.name, &mut out);
            if !kotlin && !out.is_empty() {
                break;
            }
        }
        out
    }

    /// Add the top-level Kotlin functions the call can mean and the
    /// extensions that classes in scope declare: without a receiver the
    /// functions in scope, on a value the extensions in scope that take it,
    /// and on a name that is neither a value nor a class the functions of the
    /// package it spells.
    fn add_top_level(
        &self,
        value: Option<Type<'db>>,
        out: &mut Vec<MemberId<'db>>,
        told: &mut Instantiation<'db>,
    ) {
        let (access, name) = (self.access, self.name);
        let db = access.db;
        let Some(receiver) = self.receiver else {
            out.extend(functions_in_scope(access, name));
            return;
        };
        let Some(value) = value.filter(|ty| !ty.has_error(db)) else {
            if let Some(package) = dotted_name(self.body, receiver) {
                out.extend(functions_of_package(access, &package, name));
            }
            return;
        };
        let top_level = extensions_in_scope(access, value, name);
        for extension in
            vlie_infer::extension_overloads(db, self.func, self.expr, name, value, top_level)
        {
            if !out.contains(&extension.member) {
                out.push(extension.member);
            }
            told.extensions
                .push((extension.member, extension.receiver_type_args));
        }
    }

    /// The first of `candidates` whose parameters take the call's arguments.
    fn closest(&self, candidates: &[MemberId<'db>]) -> Option<MemberId<'db>> {
        let access = self.access;
        let db = access.db;
        candidates.iter().copied().find(|id| {
            let (_, params) = call_parameters(db, access.view, *id, true);
            let mut checker = vlie_infer::SubtypeChecker::new(db, access.view);
            // A library's types are qualified, so any file's imports do.
            let source = match id.owner.origin(db) {
                vlie_salsa::DeclOrigin::Source(source) => db.lookup_file(source),
                _ => Some(access.file),
            };
            let Some(source) = source else {
                return false;
            };
            let imports = vlie_resolve::file_import_map(db, source);
            params.len() == self.args.len()
                && params.iter().zip(self.args).all(|((_, ty), &arg)| {
                    let ty = vlie_infer::resolve_type_ref_with_owner(db, &imports, ty, None);
                    !ty.has_error(db)
                        && self.inference.expr_types.get(arg).is_some_and(|actual| {
                            !actual.has_error(db) && checker.is_subtype(actual, ty)
                        })
                })
        })
    }
}

fn applied<'db>(db: &'db dyn Db, class: TypeId<'db>, args: Vec<TypeArg<'db>>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base: class,
            args: args.into(),
            outer: None,
        },
        Nullability::NotNull,
    )
}

/// The class whose members a value of type `ty` has. An array has those of
/// the array class, not of its element.
fn receiver_class<'db>(access: &Access<'db>, ty: Type<'db>) -> Option<TypeId<'db>> {
    let db = access.db;
    if !matches!(ty.kind(db), TypeKind::Array(_)) {
        return class_of(db, ty);
    }
    let (package, name) = if access.file.language(db) == Language::Java {
        ("java.lang", "Object")
    } else {
        ("kotlin", "Array")
    };
    vlie_def::resolve_type_id_from(db, access.file.file_id(db), package, name)
}

fn is_static<'db>(access: &Access<'db>, member: MemberId<'db>) -> bool {
    type_decl(access.db, access.view, member.owner)
        .member(access.db, member.index)
        .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC))
}

fn is_constructor<'db>(access: &Access<'db>, member: MemberId<'db>) -> bool {
    type_decl(access.db, access.view, member.owner)
        .member(access.db, member.index)
        .is_some_and(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
}

/// The overloads of `member`, a member of a class: the constructors of its
/// class, or the methods of its name in the class of `receiver`, or without
/// one in the class around the call that has it.
fn overloads<'db>(
    access: &Access<'db>,
    member: MemberId<'db>,
    receiver: Option<Type<'db>>,
) -> Vec<MemberId<'db>> {
    let (db, view) = (access.db, access.view);
    if is_constructor(access, member) {
        return constructors(access, member.owner);
    }
    let Some(target) = type_decl(db, view, member.owner).member(db, member.index) else {
        return vec![member];
    };
    let root = receiver
        .and_then(|ty| receiver_class(access, ty))
        .or_else(|| {
            access.classes.iter().copied().find(|&id| {
                id == member.owner || all_supertypes(db, view, id).contains(&member.owner)
            })
        })
        .unwrap_or(member.owner);
    let mut out = Vec::new();
    methods(access, root, target.name.as_str(), &mut out);
    out
}

/// The class around an unqualified call that inherits `member` from a
/// supertype, whose type arguments the member's signature takes.
fn implicit_receiver<'db>(access: &Access<'db>, member: MemberId<'db>) -> Option<Type<'db>> {
    let db = access.db;
    let class = access.classes.iter().copied().find(|&id| {
        id == member.owner || all_supertypes(db, access.view, id).contains(&member.owner)
    })?;
    if class == member.owner {
        return None;
    }
    let params = vlie_hir::class_type_params(db, access.view, class);
    let args = (0..params.len())
        .map(|index| {
            TypeArg::Invariant(Type::new(
                db,
                TypeKind::TypeParam {
                    owner: class,
                    index: index as u16,
                },
                Nullability::NotNull,
            ))
        })
        .collect();
    Some(applied(db, class, args))
}

/// The dotted name `expr` spells, `a.b` for a call `a.b.f()`, or `None` for
/// any other expression.
fn dotted_name(body: &Body<'_>, expr: ExprId<'_>) -> Option<String> {
    let mut segments: Vec<&str> = Vec::new();
    let mut at = expr;
    loop {
        match &body.exprs[at] {
            Expr::Path(path) => {
                segments.extend(path.segments.iter().rev().map(smol_str::SmolStr::as_str));
                break;
            }
            Expr::FieldAccess { receiver, name } => {
                segments.push(name.as_str());
                at = *receiver;
            }
            _ => return None,
        }
    }
    segments.reverse();
    Some(segments.join("."))
}

/// Add the accessible methods named `name` of the class `root` and its
/// supertypes, the closest of those that override each other.
fn methods<'db>(access: &Access<'db>, root: TypeId<'db>, name: &str, out: &mut Vec<MemberId<'db>>) {
    let (db, view) = (access.db, access.view);
    let name = vlie_def::Name::new(name);
    let mut seen = rustc_hash::FxHashSet::default();
    for owner in std::iter::once(root).chain(all_supertypes(db, view, root)) {
        for m in type_decl(db, view, owner).members_by_name(db, &name).iter() {
            if !matches!(m.kind, MemberDeclKind::Method { .. }) || !access.member(root, owner, m) {
                continue;
            }
            // Erase in the receiver's view, after substituting inherited type
            // arguments. An unresolved parameter cannot prove an override.
            if let Some(erased) =
                vlie_infer::erased_parameter_names(db, view, root, owner, m.member_index)
                && !seen.insert(erased)
            {
                continue;
            }
            out.push(MemberId::new(owner, m.member_index));
        }
    }
}
