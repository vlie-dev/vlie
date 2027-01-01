// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lost-call detection for added overloads.
//!
//! A call that means `old` won over every other overload already, so the
//! selection among `old` and the new one alone tells whether it still does.

use vlie_inference_overload_applicability::candidate_constraints::CandidateOps as _;
use vlie_inference_overload_applicability::overload_selection::CallSelectionOps as _;

use std::cell::OnceCell;
use std::cmp::Ordering;

use vlie_core::FileId;
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{Expr, ExprId, MemberId};
use vlie_item_tree::{Modifiers, Name};
use vlie_name_resolution::{ImportTarget, ResolvedName, StaticImport};
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Nullability, Type, TypeKind};

use crate::{ChangedSignatures, NewOverload};
use vlie_inference_call_selection::kotlin_call_selection::KotlinSelection;
use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::state::CallSelection;
use vlie_inference_context::state::{Candidate, Receiver, Site};
use vlie_inference_receiver_lookup::receiver_scope::class_with_members_of;

/// The calls and method references of the body that no longer mean the method
/// they mean once `changes` adds its overloads, in the order the body holds
/// them.
pub fn lost_calls<'db>(
    ctx: &InferenceContext<'db>,
    changes: &ChangedSignatures<'db>,
) -> Vec<ExprId<'db>> {
    if changes.overloads.is_empty() {
        return Vec::new();
    }
    let body = std::sync::Arc::clone(&ctx.bwsm);
    let imports = OnceCell::new();
    let mut lost = Vec::new();
    for (id, expr) in body.body.exprs.iter() {
        ctx.db.unwind_if_revision_cancelled();
        let Some(call) = Call::of(ctx, id, expr, &imports) else {
            continue;
        };
        let is_lost = if changes.followed.contains(&call.target) {
            call.is_reference_to_another(ctx, changes)
        } else {
            changes
                .overloads
                .iter()
                .any(|overload| call.is_lost_to(ctx, overload))
        };
        if is_lost {
            lost.push(id);
        }
    }
    lost
}

/// What a new overload is to the method a call means.
enum Standing<'db> {
    /// The call never looks at it.
    Unseen,
    /// It is where the call finds its method, and both compete.
    Beside(Site<'db>),
    /// The call finds it first, and looks no further.
    Before(Site<'db>),
}

/// How near an import or a package brings a method to a call. A nearer one
/// comes first (JLS 6.4.1, and Kotlin's order of scopes).
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// An import names it.
    Named,
    /// The package of a Kotlin file has it.
    Package,
    /// An import of all that its class has.
    All,
}

/// What stands before the `::` of a method reference.
#[derive(Copy, Clone)]
enum Reference<'db> {
    /// Nothing, as in Kotlin's `::f`.
    Bare,
    /// A value, or a class where `unbound`, whose methods it can mean; `None`
    /// for a type that isn't known.
    Qualified {
        ty: Option<Type<'db>>,
        unbound: bool,
    },
}

/// A call or a method reference with the method that it means.
pub struct Call<'a, 'db> {
    id: ExprId<'db>,
    /// The name written; `None` where it names a class.
    name: Option<&'a str>,
    /// The receiver expression.
    receiver: Option<ExprId<'db>>,
    pub args: &'a [ExprId<'db>],
    pub target: MemberId<'db>,
    /// How a method reference names its method; `None` for a call.
    reference: Option<Reference<'db>>,
    /// The imports of the file, read when a call needs them.
    imports: &'a OnceCell<Vec<StaticImport<'db>>>,
}

impl<'db> Reference<'db> {
    /// The reference `id`, which writes a qualifier.
    fn qualified(ctx: &InferenceContext<'db>, id: ExprId<'db>) -> Self {
        match vlie_inference_invocation_checks::functional_argument_checks::method_ref_qualifier(
            ctx, id, None,
        ) {
            Some((ty, bound)) => Self::Qualified {
                ty: Some(ty),
                unbound: !bound,
            },
            None => Self::Qualified {
                ty: None,
                unbound: false,
            },
        }
    }

    fn is_qualified(self) -> bool {
        matches!(self, Self::Qualified { .. })
    }
}

impl<'a, 'db> Call<'a, 'db> {
    pub fn of(
        ctx: &InferenceContext<'db>,
        id: ExprId<'db>,
        expr: &'a Expr<'db>,
        imports: &'a OnceCell<Vec<StaticImport<'db>>>,
    ) -> Option<Self> {
        let progress = &ctx.in_progress;
        let constructor = progress
            .constructor_resolutions
            .get(&id)
            .or_else(|| progress.delegated_constructors.get(&id))
            .copied();
        let member = |(owner, index)| MemberId { owner, index };
        let (name, receiver, args, target) = match expr {
            Expr::Call {
                receiver,
                method_name,
                args,
                ..
            } => match constructor {
                Some(constructor) => (None, None, args, constructor),
                None => {
                    let target = progress.call_resolutions.get(id).copied().flatten()?;
                    (Some(method_name.as_str()), *receiver, args, target)
                }
            },
            Expr::New { args, .. } | Expr::NewAnonymous { args, .. } => {
                (None, None, args, constructor?)
            }
            Expr::MethodRef {
                receiver,
                method_name,
                type_ref,
                ..
            } => {
                let target = progress.method_ref_resolutions.get(id).copied().flatten()?;
                return Some(Self {
                    id,
                    name: (!is_constructor(ctx, member(target))).then_some(method_name.as_str()),
                    receiver: *receiver,
                    args: &[],
                    target: member(target),
                    reference: Some(if receiver.is_some() || type_ref.is_some() {
                        Reference::qualified(ctx, id)
                    } else {
                        Reference::Bare
                    }),
                    imports,
                });
            }
            _ => return None,
        };
        Some(Self {
            id,
            name,
            receiver,
            args,
            target: member(target),
            reference: None,
            imports,
        })
    }

    fn is_lost_to(&self, ctx: &InferenceContext<'db>, overload: &NewOverload<'db>) -> bool {
        let standing = if overload.name.is_none() {
            self.constructor_standing(ctx, overload)
        } else {
            self.standing(ctx, overload)
        };
        match standing {
            Standing::Unseen => false,
            // Java looks for a method in the innermost class that has one of
            // the name, whatever its parameters (JLS 15.12.1).
            Standing::Before(_) if vlie_inference_context::utils::is_java(ctx) => true,
            Standing::Before(site) => {
                Candidate::new_overload(ctx, overload, site).is_none_or(|new| {
                    if self.reference.is_some() {
                        return self.reference_can_mean(ctx, new);
                    }
                    self.kotlin_selection(ctx, vec![new], self.args)
                        .applicable_candidate()
                        .is_some()
                })
            }
            Standing::Beside(site) => {
                let (Some(old), Some(new)) = (
                    Candidate::of(ctx, &member_name(self.target), site),
                    Candidate::new_overload(ctx, overload, site),
                ) else {
                    return true;
                };
                !self.settles_on_first(ctx, &[old, new], self.args)
            }
        }
    }

    pub fn kotlin_selection(
        &self,
        ctx: &InferenceContext<'db>,
        candidates: Vec<Candidate<'db>>,
        args: &[ExprId<'db>],
    ) -> KotlinSelection<'db> {
        let types = vlie_inference_invocation_checks::invocation_checks::explicit_type_args_at(
            ctx, self.id,
        );
        let arguments: Vec<_> = args.iter().map(|&arg| ctx.expr_ty(arg)).collect();
        if args == self.args {
            return KotlinSelection::of_candidates::<crate::worklist_walk::WorklistWalk>(
                ctx, candidates, self.id, &arguments, args, &types,
            );
        }
        // The written call maps its own arguments, and `args` aren't those.
        let candidates =
            vlie_inference_candidate_mapping::kotlin_candidate_members::with_explicit_type_args(
                ctx, candidates, self.id, &types,
            );
        let arguments: Vec<_> = arguments
            .iter()
            .map(|ty| vlie_inference_receiver_lookup::overload_inputs::arg_type(ctx, ty))
            .collect();
        KotlinSelection::among::<crate::worklist_walk::WorklistWalk>(
            ctx, candidates, &arguments, args,
        )
    }

    /// Whether the call invokes the first of `candidates` alone when it is
    /// given `args`.
    pub fn settles_on_first(
        &self,
        ctx: &InferenceContext<'db>,
        candidates: &[Candidate<'db>],
        args: &[ExprId<'db>],
    ) -> bool {
        if self.reference.is_some() {
            return self.reference_settles_on_first(ctx, candidates);
        }
        if !vlie_inference_context::utils::is_java(ctx) {
            return self
                .kotlin_selection(ctx, candidates.to_vec(), args)
                .settles_on_first(ctx);
        }
        let types = vlie_inference_invocation_checks::invocation_checks::explicit_type_args_at(
            ctx, self.id,
        );
        let arguments: Vec<_> = args.iter().map(|&arg| ctx.expr_ty(arg)).collect();
        CallSelection::of_candidates(ctx, candidates.to_vec(), &arguments, args, &types)
            .settles_on_first()
    }

    /// The parameters of the function type that the reference has.
    fn function_parameters(&self, ctx: &InferenceContext<'db>) -> Option<Vec<Type<'db>>> {
        let InferTy::Resolved(function) = ctx.expr_ty(self.id) else {
            return None;
        };
        vlie_inference_callback_attribution::callable_ref_target::function_parameters(ctx, function)
    }

    /// Whether the reference names its method by a class, whose methods it
    /// calls on the first argument of the function type.
    fn is_unbound(&self) -> bool {
        self.name.is_some()
            && matches!(
                self.reference,
                Some(Reference::Qualified { unbound: true, .. })
            )
    }

    /// Whether the reference denotes the first of `candidates` for the
    /// function type it has. One without a known function type is taken for
    /// lost.
    ///
    /// A class before the `::` starts two searches: for a method that takes
    /// all parameters of the function type, and for one that takes all but the
    /// first, which it is called on. Java denotes a static method of the first
    /// search only where the second finds no instance method, and an instance
    /// method of the second only where the first finds no static one
    /// (JLS 15.13.1). Kotlin takes a static method first.
    fn reference_settles_on_first(
        &self,
        ctx: &InferenceContext<'db>,
        candidates: &[Candidate<'db>],
    ) -> bool {
        let (Some(parameters), Some(first)) = (self.function_parameters(ctx), candidates.first())
        else {
            return false;
        };
        if first.varargs {
            return false;
        }
        if !self.is_unbound() {
            return settles_on_first(ctx, candidates.to_vec(), &parameters);
        }
        let java = vlie_inference_context::utils::is_java(ctx);
        let denotes_static = is_static_candidate(ctx, first);
        let of_kind = |is_static: bool| -> Vec<Candidate<'db>> {
            candidates
                .iter()
                .filter(|candidate| is_static_candidate(ctx, candidate) == is_static)
                .cloned()
                .collect()
        };
        let rest = parameters.get(1..).unwrap_or_default();
        let searched = if java {
            candidates.to_vec()
        } else {
            of_kind(denotes_static)
        };
        if denotes_static {
            settles_on_first(ctx, searched, &parameters)
                && !(java
                    && self.can_be_called_on(ctx, parameters.first())
                    && applies(ctx, of_kind(false), rest))
        } else {
            settles_on_first(ctx, searched, rest) && !applies(ctx, of_kind(true), &parameters)
        }
    }

    /// Whether `first`, the first parameter of the function type, can be an
    /// instance of the class that the reference names.
    fn can_be_called_on(&self, ctx: &InferenceContext<'db>, first: Option<&Type<'db>>) -> bool {
        let Some(Reference::Qualified { ty: Some(ty), .. }) = self.reference else {
            return true;
        };
        match (first, ty.kind(ctx.db)) {
            (Some(&first), TypeKind::Applied { base, .. }) => {
                vlie_inference_functional::reference_targets::proper_may_be_subclass_of(
                    ctx, first, *base,
                )
            }
            (first, _) => first.is_some(),
        }
    }

    /// Whether the reference of Kotlin code can mean `new`, for the function
    /// type it has.
    fn reference_can_mean(&self, ctx: &InferenceContext<'db>, new: Candidate<'db>) -> bool {
        self.function_parameters(ctx).is_none_or(|parameters| {
            let on_first = self.is_unbound() && !is_static_candidate(ctx, &new);
            let arguments = parameters.get(usize::from(on_first)..);
            arguments.is_some_and(|arguments| applies(ctx, vec![new], arguments))
        })
    }

    fn constructor_standing(
        &self,
        ctx: &InferenceContext<'db>,
        overload: &NewOverload<'db>,
    ) -> Standing<'db> {
        if self.name.is_some() || self.target.owner != overload.member.owner {
            return Standing::Unseen;
        }
        let made = match ctx.expr_ty(self.id) {
            InferTy::Resolved(ty) => class_with_members_of(ctx, ty, overload.member.owner),
            _ => None,
        };
        Standing::Beside(match made {
            Some(class) if self.reference.is_none() => Site::Receiver(Receiver::written(class)),
            Some(_) => Site::Declared,
            // `this(...)` and `super(...)` make no value.
            None => Site::ImplicitSelf,
        })
    }

    /// Where the call finds `overload` beside where it finds its method.
    fn standing(&self, ctx: &InferenceContext<'db>, overload: &NewOverload<'db>) -> Standing<'db> {
        let (Some(name), Some(new_name)) = (self.name, &overload.name) else {
            return Standing::Unseen;
        };
        // An extension yields to a member that takes the call, and so does a
        // top-level function.
        let extension = !vlie_inference_context::utils::is_java(ctx)
            && vlie_inference_type_attribution::invocation_types::is_extension_function(
                ctx,
                &member_name(self.target),
            );
        let has_old = |ty: Type<'db>| {
            !extension && class_with_members_of(ctx, ty, self.target.owner).is_some()
        };
        for (ty, site) in self.receivers(ctx) {
            let has_new = name == new_name && reaches(ctx, ty, overload);
            match (has_new, has_old(ty)) {
                (true, true) => return Standing::Beside(site),
                (true, false) => return Standing::Before(site),
                (false, true) => return Standing::Unseen,
                (false, false) => {}
            }
        }
        if self.receiver.is_some() || self.reference.is_some_and(Reference::is_qualified) {
            return Standing::Unseen;
        }
        let Some(new) = self.level_of_new(ctx, overload, name) else {
            return Standing::Unseen;
        };
        match new.cmp(&level_of(ctx, self.target, name)) {
            Ordering::Less => Standing::Before(Site::Declared),
            Ordering::Equal => Standing::Beside(Site::Declared),
            Ordering::Greater => Standing::Unseen,
        }
    }

    /// The types that have the methods the call can mean, nearest first: that
    /// of its receiver, or those of the implicit ones.
    fn receivers(&self, ctx: &InferenceContext<'db>) -> Vec<(Type<'db>, Site<'db>)> {
        if let Some(Reference::Qualified { ty, unbound }) = self.reference {
            let site = |ty: Type<'db>| match ty.kind(ctx.db) {
                // The class alone leaves its type variables open.
                TypeKind::Applied { args, .. } if unbound && args.is_empty() => Site::Declared,
                _ => Site::Receiver(Receiver::written(ty)),
            };
            return ty.map(|ty| (ty, site(ty))).into_iter().collect();
        }
        if let Some(receiver) = self.receiver {
            let (ty, site) = self.receiver_type(ctx, receiver);
            return ty.map(|ty| (ty, site)).into_iter().collect();
        }
        if vlie_inference_context::utils::is_java(ctx) {
            vlie_inference_type_lookup::body_scope_type_lookup::implicit_receiver_candidates(ctx)
                .into_iter()
                .map(|ty| (ty, Site::ImplicitSelf))
                .collect()
        } else {
            vlie_inference_receiver_lookup::receiver_scope::implicit_receivers(ctx, self.id)
                .into_iter()
                .map(|ty| (ty, Site::Receiver(Receiver::written(ty))))
                .collect()
        }
    }

    /// Where the changed call finds `overload`, the method that it calls, and
    /// the type that has it there; no type for a constructor or an import.
    pub fn site_of(
        &self,
        ctx: &InferenceContext<'db>,
        overload: &NewOverload<'db>,
    ) -> Option<(Site<'db>, Option<Type<'db>>)> {
        if overload.name.is_none() {
            return match self.constructor_standing(ctx, overload) {
                Standing::Beside(site) => Some((site, None)),
                _ => None,
            };
        }
        if let Some((ty, site)) = self
            .receivers(ctx)
            .into_iter()
            .find(|&(ty, _)| reaches(ctx, ty, overload))
        {
            return Some((site, Some(ty)));
        }
        let name = self.name_after(overload)?;
        self.level_of_new(ctx, overload, name)?;
        Some((Site::Declared, None))
    }

    /// The name that the changed call has for `overload`: an import's alias
    /// for it stays.
    fn name_after(&self, overload: &'a NewOverload<'db>) -> Option<&'a str> {
        if self.name == overload.renamed_from.as_deref() {
            overload.name.as_deref()
        } else {
            self.name
        }
    }

    /// How near an import brings `overload` to a call that writes `name`.
    fn level_of_new(
        &self,
        ctx: &InferenceContext<'db>,
        overload: &NewOverload<'db>,
        name: &str,
    ) -> Option<Level> {
        let new_name = overload.name.as_ref()?;
        if !overload.inherited || !is_static(ctx, overload.member) {
            return None;
        }
        let level = |import: &StaticImport<'db>| match &import.names {
            // The change writes the new name in an import of the old one.
            Some((member, given)) => {
                let names_it = member.as_str() == new_name
                    || overload.renamed_from.as_deref() == Some(member.as_str());
                let given = if given == member {
                    new_name.as_str()
                } else {
                    given.as_str()
                };
                (names_it && given == name).then_some(Level::Named)
            }
            None => (new_name == name).then_some(Level::All),
        };
        self.imports(ctx)
            .iter()
            .filter(|import| reaches(ctx, class_type(ctx, import.class), overload))
            .filter_map(level)
            .min()
    }

    fn imports(&self, ctx: &InferenceContext<'db>) -> &'a [StaticImport<'db>] {
        self.imports.get_or_init(|| {
            ctx.db
                .lookup_file(ctx.fim().file)
                .map(|file| vlie_name_resolution::static_imports(ctx.db, file))
                .unwrap_or_default()
        })
    }

    /// The other methods that imports and the package bring to the changed
    /// call, which finds `overload` that way too, under the name that it then
    /// has, each with how near it is beside `overload`.
    pub fn imported_beside(
        &self,
        ctx: &InferenceContext<'db>,
        overload: &NewOverload<'db>,
    ) -> Vec<(Ordering, ResolvedName<'db>)> {
        let (Some(name), Some(file)) = (
            self.name_after(overload),
            ctx.db.lookup_file(ctx.fim().file),
        ) else {
            return Vec::new();
        };
        let Some(new) = self.level_of_new(ctx, overload, name) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for import in self.imports(ctx) {
            let (level, member) = match &import.names {
                Some((member, given)) if given.as_str() == name => (Level::Named, member.as_str()),
                None => (Level::All, name),
                Some(_) => continue,
            };
            for member in
                vlie_name_resolution::members_imported_from(ctx.db, file, import.class, member)
            {
                if is_method(ctx, member) {
                    found.push((level.cmp(&new), member_name(member)));
                }
            }
        }
        if !vlie_inference_context::utils::is_java(ctx) {
            for function in
                vlie_inference_expression_disambiguation::callable_ref_mod::referenced_names(
                    ctx, self.id, name,
                )
            {
                let level = match function {
                    ResolvedName::Member {
                        owner,
                        member_index,
                    } if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) => {
                        level_of(ctx, MemberId::new(owner, member_index), name)
                    }
                    ResolvedName::TopLevelFn { file, .. } => level_of_function(ctx, file, name),
                    _ => continue,
                };
                found.push((level.cmp(&new), function));
            }
        }
        found
    }

    /// Whether the changed call finds a local Kotlin function under its name
    /// for `overload` first.
    pub fn finds_local_function(
        &self,
        ctx: &InferenceContext<'db>,
        overload: &NewOverload<'db>,
    ) -> bool {
        self.receiver.is_none()
            && !vlie_inference_context::utils::is_java(ctx)
            && self.name_after(overload).is_some_and(|name| {
                vlie_inference_expression_disambiguation::callable_ref_mod::referenced_names(
                    ctx, self.id, name,
                )
                .iter()
                .any(|found| {
                    vlie_inference_receiver_lookup::call_site::is_local_function_declaration(
                        ctx, found,
                    )
                })
            })
    }

    /// Whether the reference to a renamed method of Java code means another
    /// one of the new name, or none for certain. In Kotlin code the walk
    /// itself finds the methods of the new name.
    fn is_reference_to_another(
        &self,
        ctx: &InferenceContext<'db>,
        changes: &ChangedSignatures<'db>,
    ) -> bool {
        if self.reference.is_none() || !vlie_inference_context::utils::is_java(ctx) {
            return false;
        }
        let Some((overload, name)) = changes
            .overloads
            .iter()
            .filter(|overload| overload.renamed_from.is_some())
            .find_map(|overload| Some((overload, overload.name.as_ref()?)))
        else {
            return false;
        };
        let rivals: Vec<_> =
            vlie_inference_invocation_checks::functional_argument_checks::reference_candidates(
                ctx, self.id, name,
            )
            .into_iter()
            .filter(|name| !is_followed(changes, name))
            .collect();
        if rivals.is_empty() {
            return false;
        }
        let candidates = self.site_of(ctx, overload).and_then(|(site, _)| {
            std::iter::once(Candidate::new_overload(ctx, overload, site))
                .chain(rivals.iter().map(|name| Candidate::of(ctx, name, site)))
                .collect::<Option<Vec<_>>>()
        });
        candidates.is_none_or(|candidates| !self.settles_on_first(ctx, &candidates, &[]))
    }

    /// The type whose members `receiver` gives the call, and the site of a
    /// candidate there.
    fn receiver_type(
        &self,
        ctx: &InferenceContext<'db>,
        receiver: ExprId<'db>,
    ) -> (Option<Type<'db>>, Site<'db>) {
        let named = ctx.in_progress.path_resolutions.get(receiver);
        if let Some(&ResolvedName::Type(class)) = named {
            return (Some(class_type(ctx, class)), Site::Declared);
        }
        match ctx.receiver_ty(receiver) {
            InferTy::Resolved(ty) => (Some(ty), Site::Receiver(Receiver::written(ty))),
            _ => (None, Site::Declared),
        }
    }
}

/// Whether a method that takes arguments of the types `arguments` is the first
/// of `candidates` alone.
fn settles_on_first<'db>(
    ctx: &InferenceContext<'db>,
    candidates: Vec<Candidate<'db>>,
    arguments: &[Type<'db>],
) -> bool {
    if vlie_inference_context::utils::is_java(ctx) {
        CallSelection::among(ctx, candidates, arguments, &[]).settles_on_first()
    } else {
        KotlinSelection::among::<crate::worklist_walk::WorklistWalk>(
            ctx,
            candidates,
            arguments,
            &[],
        )
        .settles_on_first(ctx)
    }
}

/// Whether one of `candidates` takes arguments of the types `arguments`.
fn applies<'db>(
    ctx: &InferenceContext<'db>,
    candidates: Vec<Candidate<'db>>,
    arguments: &[Type<'db>],
) -> bool {
    if vlie_inference_context::utils::is_java(ctx) {
        let found = CallSelection::among(ctx, candidates, arguments, &[]);
        found.applicable_candidate().is_some()
    } else {
        let found = KotlinSelection::among::<crate::worklist_walk::WorklistWalk>(
            ctx,
            candidates,
            arguments,
            &[],
        );
        found.applicable_candidate().is_some()
    }
}

/// Whether `candidate` is a static method of Java code.
fn is_static_candidate<'db>(ctx: &InferenceContext<'db>, candidate: &Candidate<'db>) -> bool {
    matches!(candidate.name, ResolvedName::Member { owner, member_index }
        if is_static(ctx, MemberId::new(owner, member_index)))
}

/// Whether `name` is a method that `changes` rewrites with its uses.
pub fn is_followed<'db>(changes: &ChangedSignatures<'db>, name: &ResolvedName<'db>) -> bool {
    matches!(*name, ResolvedName::Member { owner, member_index }
        if changes.followed.contains(&MemberId::new(owner, member_index)))
}

/// Member name.
pub fn member_name(member: MemberId<'_>) -> ResolvedName<'_> {
    ResolvedName::Member {
        owner: member.owner,
        member_index: member.index,
    }
}

fn is_constructor<'db>(ctx: &InferenceContext<'db>, member: MemberId<'db>) -> bool {
    ctx.type_decl(member.owner)
        .member(ctx.db, member.index)
        .is_some_and(|member| matches!(member.kind, MemberDeclKind::Constructor { .. }))
}

fn is_method<'db>(ctx: &InferenceContext<'db>, member: MemberId<'db>) -> bool {
    ctx.type_decl(member.owner)
        .member(ctx.db, member.index)
        .is_some_and(|member| matches!(member.kind, MemberDeclKind::Method { .. }))
}

fn is_static<'db>(ctx: &InferenceContext<'db>, member: MemberId<'db>) -> bool {
    ctx.type_decl(member.owner)
        .member(ctx.db, member.index)
        .is_some_and(|member| member.modifiers.contains(Modifiers::STATIC))
}

/// Whether a value of type `ty` has `overload` for a member.
fn reaches<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, overload: &NewOverload<'db>) -> bool {
    let class = overload.member.owner;
    class_with_members_of(ctx, ty, class).is_some()
        && (overload.inherited || names_class(ctx, ty, class))
}

/// How near an import or the package brings `member`, no member of a class
/// around the call, to a call that writes `name`.
fn level_of<'db>(ctx: &InferenceContext<'db>, member: MemberId<'db>, name: &str) -> Level {
    let named = ctx.fim().explicit.get(name).is_some_and(|targets| {
        targets.iter().any(
            |target| matches!(target, ImportTarget::Member { owner, .. } if *owner == member.owner),
        )
    });
    if named {
        return Level::Named;
    }
    let package = &ctx.fim().package;
    let segments = package.iter().flat_map(|package| package.segments());
    let in_package = ctx.type_decl(member.owner).is_kotlin_file_facade(ctx.db)
        && segments.map(Name::as_str).eq(member
            .owner
            .fqn_ref(ctx.db)
            .package
            .split('.')
            .filter(|segment| !segment.is_empty()));
    if in_package {
        Level::Package
    } else {
        Level::All
    }
}

/// As [`level_of`], for a top-level function that the source `file` declares.
fn level_of_function(ctx: &InferenceContext<'_>, file: FileId, name: &str) -> Level {
    if ctx.fim().explicit.contains_key(name) {
        return Level::Named;
    }
    let package = ctx.db.lookup_file(file).map(|file| {
        vlie_item_tree::queries::item_tree(ctx.db, file)
            .package
            .clone()
    });
    if package.as_ref() == Some(&ctx.fim().package) {
        Level::Package
    } else {
        Level::All
    }
}

fn names_class<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, class: TypeId<'db>) -> bool {
    matches!(ty.kind(ctx.db), TypeKind::Applied { base, .. } if *base == class)
}

fn class_type<'db>(ctx: &InferenceContext<'db>, class: TypeId<'db>) -> Type<'db> {
    let kind = TypeKind::Applied {
        base: class,
        args: Box::default(),
        outer: None,
    };
    Type::new(ctx.db, kind, Nullability::NotNull)
}
