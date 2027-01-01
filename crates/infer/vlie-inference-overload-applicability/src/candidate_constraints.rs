// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Candidate constraints.

use vlie_inference_receiver_lookup::property_declarations::BodyClassType;

use smol_str::SmolStr;
use vlie_hir_queries::{FunctionLoc, MemberId};
use vlie_item_tree::TypeRef;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::ChangedSignatures;
use vlie_inference_context::context::{
    InferenceContext, resolve_type_ref_impl, resolve_type_ref_with_owner,
    resolve_type_ref_with_type_params,
};
use vlie_type_relations::member_parameters::{
    DeclaredSignature, declared_signature, source_signature,
};

use vlie_inference_context::state::ClsSubst;

/// The receiver of a call through an expression or a type, as the class
/// whose member is looked up sees it.
use vlie_inference_context::state::Candidate;
use vlie_inference_context::state::CandidateResult;
use vlie_inference_context::state::OwnTypeParams;
use vlie_inference_context::state::Receiver;
use vlie_inference_context::state::Site;
use vlie_inference_context::state::TypeArgFit;
use vlie_inference_member_attribution::candidate_receiver_result::receiver_result;
use vlie_inference_receiver_lookup::candidate_signatures::Scope;
use vlie_inference_receiver_lookup::candidate_signatures::expression_body_result;
use vlie_inference_receiver_lookup::candidate_signatures::owner_arguments;
use vlie_inference_receiver_lookup::candidate_signatures::parameter_seen_by_caller;
use vlie_inference_type_attribution::candidate_throws_types::throws_type_params;

/// Operations on [`vlie_inference_context::state::Candidate`].
pub trait CandidateOps<'db>: Sized {
    /// The candidate `name` is, reached through `site`. `None` when `name`
    /// isn't a method, a constructor or a top-level function, or its
    /// declaration can't be read.
    fn of(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>, site: Site<'db>) -> Option<Self>;
    /// The extension function `name`, with its receiver as the first
    /// parameter, reached through `site`: a member extension of a generic
    /// class takes that class's arguments from the dispatch receiver
    /// (`crate::receiver_reachability::Reached::site`). `None` for anything else.
    fn extension_function(
        ctx: &InferenceContext<'db>,
        name: &ResolvedName<'db>,
        site: Site<'db>,
    ) -> Option<Self>;
    /// The extension function `name` that is a member of a class of type
    /// `dispatch` or of one of its supertypes, with its receiver as the
    /// first parameter.
    fn member_extension_function(
        ctx: &InferenceContext<'db>,
        name: &ResolvedName<'db>,
        dispatch: Type<'db>,
    ) -> Option<Self>;
    /// The extension property `name` as a function of its receiver, the
    /// candidate's one parameter, that gives the property's type. `None` for
    /// anything else.
    fn extension_property(
        ctx: &InferenceContext<'db>,
        name: &ResolvedName<'db>,
        dispatch: Option<Type<'db>>,
    ) -> Option<Self>;
    /// A Kotlin operator extension function found in scope, resolving its
    /// receiver as the first parameter so every operand constrains the same
    /// generic types.
    fn operator_function(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> Option<Self>;
    /// The method that `overload` adds, as a call at `site` reads it.
    fn new_overload(
        ctx: &InferenceContext<'db>,
        overload: &vlie_inference_context::NewOverload<'db>,
        site: Site<'db>,
    ) -> Option<Self>;
    fn from_declared(
        ctx: &InferenceContext<'db>,
        name: &ResolvedName<'db>,
        site: Site<'db>,
        declared: Declared<'db>,
    ) -> Self;
}

impl<'db> CandidateOps<'db> for vlie_inference_context::state::Candidate<'db> {
    /// The candidate `name` is, reached through `site`. `None` when `name`
    /// isn't a method, a constructor or a top-level function, or its
    /// declaration can't be read.
    fn of(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>, site: Site<'db>) -> Option<Self> {
        Some(Self::from_declared(
            ctx,
            name,
            site,
            Declared::read(ctx, name)?,
        ))
    }

    /// The extension function `name`, with its receiver as the first
    /// parameter, reached through `site`: a member extension of a generic
    /// class takes that class's arguments from the dispatch receiver
    /// (`crate::receiver_reachability::Reached::site`). `None` for anything else.
    fn extension_function(
        ctx: &InferenceContext<'db>,
        name: &ResolvedName<'db>,
        site: Site<'db>,
    ) -> Option<Self> {
        let (file, index) = match *name {
            ResolvedName::TopLevelFn { file, item_index } => (file, item_index),
            ResolvedName::Member {
                owner,
                member_index,
            } if ctx.type_decl(owner).is_kotlin_file_facade(ctx.db) => match owner.origin(ctx.db) {
                DeclOrigin::Source(file) => (file, member_index),
                DeclOrigin::Bytecode => {
                    let receiver = ctx.type_decl(owner).kotlin_receiver_type(member_index)?;
                    let declared = Declared::member(ctx, owner, member_index, Some(&receiver))?;
                    return Some(Self::from_declared(ctx, name, site, declared));
                }
                _ => return None,
            },
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => {
                let (receiver, _) =
                    vlie_inference_receiver_lookup::call_site::declared_extension_receiver(
                        ctx, name,
                    )?;
                let declared = Declared::member(ctx, owner, member_index, Some(&receiver))?;
                return Some(Self::from_declared(ctx, name, site, declared));
            }
            _ => return None,
        };
        let tree = ctx.declarations(ctx.db.lookup_file(file)?);
        let vlie_item_tree::Item::Function(function) = tree.items.get(index as usize)? else {
            return None;
        };
        function.receiver_type.as_ref()?;
        let declared = Declared::top_level(ctx, file, index, true)?;
        Some(Self::from_declared(ctx, name, site, declared))
    }

    /// The extension function `name` that is a member of a class of type
    /// `dispatch` or of one of its supertypes, with its receiver as the
    /// first parameter.
    fn member_extension_function(
        ctx: &InferenceContext<'db>,
        name: &ResolvedName<'db>,
        dispatch: Type<'db>,
    ) -> Option<Self> {
        let ResolvedName::Member {
            owner,
            member_index,
        } = *name
        else {
            return None;
        };
        let (receiver, _) =
            vlie_inference_receiver_lookup::call_site::declared_extension_receiver(ctx, name)?;
        let declared = Declared::member(ctx, owner, member_index, Some(&receiver))?;
        let site = Site::dispatched(ctx, dispatch, owner);
        Some(Self::from_declared(ctx, name, site, declared))
    }

    /// The extension property `name` as a function of its receiver, the
    /// candidate's one parameter, that gives the property's type. `None` for
    /// anything else.
    fn extension_property(
        ctx: &InferenceContext<'db>,
        name: &ResolvedName<'db>,
        dispatch: Option<Type<'db>>,
    ) -> Option<Self> {
        let (ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        }) = *name
        else {
            return None;
        };
        let declared = Declared::extension_property(ctx, owner, member_index)?;
        let site = dispatch.map_or(Site::Declared, |whole| Site::dispatched(ctx, whole, owner));
        Some(Self::from_declared(ctx, name, site, declared))
    }

    /// A Kotlin operator extension function found in scope, resolving its
    /// receiver as the first parameter so every operand constrains the same
    /// generic types.
    fn operator_function(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> Option<Self> {
        use vlie_item_tree::{Item, MemberItem, Modifiers, Visibility};

        let (file, index, class) = match *name {
            ResolvedName::TopLevelFn { file, item_index } => (file, item_index, None),
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => {
                let facade = ctx.type_decl(owner).is_kotlin_file_facade(ctx.db);
                match owner.origin(ctx.db) {
                    DeclOrigin::Source(file) => (file, member_index, (!facade).then_some(owner)),
                    // Kotlin metadata keeps the receiver apart from the value
                    // parameters; without it, the receiver is the first JVM
                    // parameter already. The operator flag isn't always
                    // available for compiled Kotlin.
                    DeclOrigin::Bytecode if facade => {
                        let extended = ctx.type_decl(owner).kotlin_receiver_type(member_index);
                        let declared =
                            Declared::member(ctx, owner, member_index, extended.as_ref())?;
                        return Some(Self::from_declared(ctx, name, Site::Declared, declared));
                    }
                    _ => return None,
                }
            }
            _ => return None,
        };
        let tree = ctx.declarations(ctx.db.lookup_file(file)?);
        let function = if let Some(owner) = class {
            let item = vlie_declaration_index::class_item_for_fqn(tree, &owner.fqn(ctx.db))?;
            let MemberItem::Method(f) = item.members.get(index as usize)? else {
                return None;
            };
            f
        } else {
            let Item::Function(f) = tree.items.get(index as usize)? else {
                return None;
            };
            f
        };
        if function.receiver_type.is_none()
            || !function.modifiers.contains(Modifiers::OPERATOR)
            || function.params.iter().any(|p| p.has_default)
            || (function.visibility == Visibility::Private
                && !vlie_salsa::same_declaring_file(ctx.db, file, ctx.file))
        {
            return None;
        }
        let declared = match class {
            Some(owner) => Declared::member(ctx, owner, index, function.receiver_type.as_ref())?,
            None => Declared::top_level(ctx, file, index, true)?,
        };
        Some(Self::from_declared(ctx, name, Site::Declared, declared))
    }

    /// The method that `overload` adds, as a call at `site` reads it.
    fn new_overload(
        ctx: &InferenceContext<'db>,
        overload: &vlie_inference_context::NewOverload<'db>,
        site: Site<'db>,
    ) -> Option<Self> {
        let member = overload.member;
        let name = ResolvedName::Member {
            owner: member.owner,
            member_index: member.index,
        };
        let mut declared = Declared::member(ctx, member.owner, member.index, None)?;
        let last = overload.parameters.len().saturating_sub(1);
        declared.varargs = overload.variadic;
        declared.params = overload
            .parameters
            .iter()
            .enumerate()
            .map(|(index, &ty)| {
                parameter_seen_by_caller(ctx, member, ty, overload.variadic && index == last)
            })
            .collect();
        let mut candidate = Self::from_declared(ctx, &name, site, declared);
        candidate.accessible |= overload.access_changes;
        Some(candidate)
    }

    fn from_declared(
        ctx: &InferenceContext<'db>,
        name: &ResolvedName<'db>,
        site: Site<'db>,
        declared: Declared<'db>,
    ) -> Self {
        let owner = match name {
            ResolvedName::Member { owner, .. }
            | ResolvedName::Extension {
                receiver: owner, ..
            } => Some(*owner),
            _ => None,
        };
        let java = vlie_inference_context::utils::is_java(ctx);
        let (implicit_self, receiver) = match site {
            Site::ImplicitSelf => (true, None),
            Site::Receiver(r) => (false, Some(r)),
            Site::Declared => (false, None),
        };
        let dispatch = receiver
            .filter(|_| declared.extended.is_some())
            .map(|receiver| receiver.whole);
        let raw = vlie_inference_invocation_checks::invocation_checks::is_erased_by_raw_type(
            ctx,
            name,
            implicit_self,
            receiver.and_then(|r| r.written),
        );
        let accessible =
            vlie_inference_invocation_checks::invocation_checks::member_accessible(ctx, name);
        let is_abstract =
            vlie_inference_receiver_lookup::overload_inputs::is_abstract_member(ctx, name);
        if raw {
            return Candidate {
                name: name.clone(),
                method_name: declared.method_name,
                type_params: None,
                params: declared
                    .params
                    .into_iter()
                    .map(|p| {
                        vlie_inference_type_attribution::application_diagnostics::erasure(ctx, p)
                    })
                    .collect(),
                kotlin_mapping: None,
                result: declared.result.map(|t| {
                    vlie_inference_type_attribution::application_diagnostics::erasure(ctx, t)
                }),
                varargs: declared.varargs,
                polymorphic_signature: java && declared.polymorphic_signature,
                throws: Vec::new(),
                thrown: declared
                    .thrown
                    .into_iter()
                    .map(|t| {
                        vlie_inference_type_attribution::application_diagnostics::erasure(ctx, t)
                    })
                    .collect(),
                accessible,
                is_abstract,
                cls_subst: None,
                type_arg_fit: TypeArgFit::Fits,
                called_on: None,
                dispatch,
                extended: declared.extended.map(|t| {
                    vlie_inference_type_attribution::application_diagnostics::erasure(ctx, t)
                }),
            };
        }
        // The declaring class's type variables in the formal types: through
        // the enclosing class's own parameterization for an unqualified call
        // (JLS 15.12.1), through the receiver's arguments, the receiver
        // capture-converted first, for a Java call through a receiver (JLS
        // 15.12.2.2), so `add(1)` on a `List<? extends Number>` meets a
        // captured `E` and `add("x")` on a `List<Integer>` meets `Integer`.
        let cls_subst: Option<ClsSubst<'db>> = owner.and_then(|owner| match site {
            Site::ImplicitSelf => {
                vlie_inference_member_attribution::member_access_and_type_resolution::implicit_self_type_args_for_owner(ctx, owner)
                    .map(|solved| (owner, solved))
            }
            Site::Receiver(r) if java => {
                vlie_inference_member_attribution::member_access_and_type_resolution::java_captured_type_args(ctx, owner, r.ty)
                    .map(|solved| (owner, solved))
            }
            Site::Receiver(r) => owner_arguments(ctx, owner, r.ty).map(|args| {
                (
                    owner,
                    vlie_inference_member_attribution::member_access_and_type_resolution::type_args_as_solved(ctx, owner, &args),
                )
            }),
            Site::Declared => None,
        });
        let substitute = |t: Type<'db>| match &cls_subst {
            Some((owner, solved)) => {
                vlie_inference_context::utils::substitute_type_params(ctx, *owner, t, solved)
            }
            None => t,
        };
        // A parameter, a type parameter's bound or a thrown type that names an
        // enclosing class's type parameter takes its argument from the
        // receiver's enclosing type.
        let enclosing = owner
            .zip(receiver)
            .map(|(owner, r)| {
                vlie_inference_type_lookup::body_scope_type_lookup::EnclosingTypes::of(
                    ctx, owner, r.ty,
                )
            })
            .unwrap_or_default();
        let read = |t: Type<'db>| enclosing.substitute(ctx.db, substitute(t));
        // A Java call meets Java parameter types, which have no nullness
        // (JLS 4.1), whatever the reading of an enclosing class's type
        // variable left on one: a `@Nullable E` argument fits an `E`
        // parameter.
        let params = declared
            .params
            .into_iter()
            .map(|p| {
                let p = read(p);
                if java
                    && matches!(
                        p.kind(ctx.db),
                        TypeKind::Applied { .. }
                            | TypeKind::Array(_)
                            | TypeKind::TypeParam { .. }
                            | TypeKind::Captured { .. }
                    )
                {
                    Type::new(ctx.db, p.kind(ctx.db).clone(), Nullability::Unknown)
                } else {
                    p
                }
            })
            .collect();
        let extended = declared.extended.map(read);
        // A method's bound `T : G` on a projected self-typed receiver
        // denotes that receiver's captured G. Ordinary signature projection
        // still reads the upper approximation for other member types.
        let captured_args = if !java
            && let Some((owner, receiver)) = owner.zip(receiver)
            && declared.type_params.as_ref().is_some_and(|own| {
                own.bounds.iter().flatten().any(|bound| {
                    matches!(bound.kind(ctx.db), TypeKind::TypeParam { owner: bound_owner, .. }
                        if *bound_owner == owner)
                })
            }) {
            let captured = vlie_inference_context::utils::capture_kotlin_type(
                ctx,
                receiver.ty,
                vlie_type_model::CaptureSite::Receiver,
            );
            owner_arguments(ctx, owner, captured)
        } else {
            None
        };
        let read_bound = |bound: Type<'db>| {
            if let TypeKind::TypeParam {
                owner: bound_owner,
                index,
            } = bound.kind(ctx.db)
                && Some(*bound_owner) == owner
                && let Some(captured) = captured_args
                    .as_ref()
                    .and_then(|args| args.get(usize::from(*index)))
                    .and_then(TypeArg::inner)
                && vlie_inference_constraints_kotlin::recursive_receiver_capture(ctx.db, captured)
            {
                if bound.nullability(ctx.db) == Nullability::Nullable {
                    return captured.or_null(ctx.db);
                }
                return captured;
            }
            read(bound)
        };
        let type_params = declared.type_params.map(|own| OwnTypeParams {
            bounds: own
                .bounds
                .into_iter()
                .map(|bounds| bounds.into_iter().map(read_bound).collect())
                .collect(),
            ..own
        });
        let result = match (owner, site) {
            (Some(owner), Site::Receiver(r)) => declared
                .result
                .map(|t| enclosing.substitute(ctx.db, receiver_result(ctx, owner, t, r))),
            _ => declared.result.map(read),
        };
        Candidate {
            name: name.clone(),
            method_name: declared.method_name,
            type_params,
            params,
            kotlin_mapping: None,
            result,
            varargs: declared.varargs,
            polymorphic_signature: java && declared.polymorphic_signature,
            throws: declared.throws,
            thrown: declared.thrown.into_iter().map(read).collect(),
            accessible,
            is_abstract,
            cls_subst,
            type_arg_fit: TypeArgFit::Fits,
            called_on: None,
            dispatch,
            extended,
        }
    }
}

/// A method's declaration, its types resolved in the scope that declares
/// them, before any site substitutes the declaring class's type variables.
pub struct Declared<'db> {
    pub method_name: SmolStr,
    pub type_params: Option<OwnTypeParams<'db>>,
    pub params: Vec<Type<'db>>,
    pub result: CandidateResult<'db>,
    pub varargs: bool,
    pub polymorphic_signature: bool,
    pub throws: Vec<u16>,
    pub thrown: Vec<Type<'db>>,
    /// The receiver type a Kotlin extension function declares.
    pub extended: Option<Type<'db>>,
}

impl<'db> Declared<'db> {
    fn read(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> Option<Self> {
        match name {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => {
                // A member of a Kotlin file's facade is a top-level function,
                // its extension receiver Java's first parameter.
                if let DeclOrigin::Source(file) = owner.origin(ctx.db)
                    && ctx.type_decl(*owner).is_kotlin_file_facade(ctx.db)
                {
                    return Self::top_level(ctx, file, *member_index, true);
                }
                Self::member(ctx, *owner, *member_index, None)
            }
            ResolvedName::TopLevelFn { file, item_index } => Self::top_level(
                ctx,
                *file,
                *item_index,
                vlie_inference_context::utils::is_java(ctx),
            ),
            _ => None,
        }
    }

    /// The method or constructor at `member_index` of `owner`.
    fn member(
        ctx: &InferenceContext<'db>,
        owner: TypeId<'db>,
        member_index: u32,
        extension_receiver: Option<&TypeRef>,
    ) -> Option<Self> {
        Self::with_member_scope(
            ctx,
            owner,
            member_index,
            extension_receiver,
            |signature, method_owner, resolve, result| {
                let mut declared = Self::finish(ctx, signature, method_owner, resolve, result);
                declared.change_parameters(
                    ctx,
                    MemberId {
                        owner,
                        index: member_index,
                    },
                );
                if !vlie_inference_context::utils::is_java(ctx) && !signature.constructor {
                    let name = ResolvedName::Member {
                        owner,
                        member_index,
                    };
                    declared.extended =
                        vlie_inference_receiver_lookup::call_site::declared_extension_receiver(
                            ctx, &name,
                        )
                        .map(|(receiver, _)| resolve(&receiver));
                }
                if extension_receiver.is_none() {
                    let mut enhanced_ret =
                        signature.ret.is_some().then_some(declared.result.probe());
                    vlie_type_nullability_java::enhance_java_member_signature(
                        ctx.nullability_scope(),
                        owner,
                        member_index,
                        &signature.params,
                        signature.ret.as_ref(),
                        &mut declared.params,
                        &mut enhanced_ret,
                    );
                    if let Some(ret) = enhanced_ret {
                        declared.result = CandidateResult::declared(ret);
                    }
                }
                declared
            },
        )
    }

    /// The declared return type of the method at `member_index` of `owner`,
    /// or `None` for a constructor or non-method member.
    fn member_result(
        ctx: &InferenceContext<'db>,
        owner: TypeId<'db>,
        member_index: u32,
    ) -> Option<CandidateResult<'db>> {
        Self::with_member_scope(ctx, owner, member_index, None, |signature, _, _, result| {
            if signature.constructor {
                return None;
            }
            let mut enhanced = signature.ret.is_some().then_some(result.probe());
            vlie_type_nullability_java::enhance_java_member_signature(
                ctx.nullability_scope(),
                owner,
                member_index,
                &signature.params,
                signature.ret.as_ref(),
                &mut [],
                &mut enhanced,
            );
            Some(enhanced.map_or(result, CandidateResult::declared))
        })
        .flatten()
    }

    /// Resolve a method or constructor's declaration scope and return type
    /// once, then pass the resolved signature, method type-parameter owner,
    /// scope resolver, and result to `build`.
    fn with_member_scope<R>(
        ctx: &InferenceContext<'db>,
        owner: TypeId<'db>,
        member_index: u32,
        extension_receiver: Option<&TypeRef>,
        build: impl FnOnce(
            &DeclaredSignature,
            Option<TypeId<'db>>,
            &dyn Fn(&TypeRef) -> Type<'db>,
            CandidateResult<'db>,
        ) -> R,
    ) -> Option<R> {
        let scope = match owner.origin(ctx.db) {
            DeclOrigin::Source(file) => Scope::Source(vlie_name_resolution::file_import_map(
                ctx.db,
                ctx.db.lookup_file(file)?,
            )),
            DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => Scope::Body,
            DeclOrigin::Bytecode => Scope::ClassFile,
            DeclOrigin::Error
                if vlie_declaration_index::is_kotlin_builtin(owner.fqn_ref(ctx.db)) =>
            {
                Scope::ClassFile
            }
            _ => return None,
        };
        let mut signature = declared_signature(ctx.db, ctx.view, owner, member_index)?;
        if let Some(receiver) = extension_receiver {
            signature.params.insert(0, receiver.clone());
        }
        let method_owner = if signature.type_params.is_empty() {
            None
        } else {
            Some(vlie_hir_queries::method_type_param_owner(
                ctx.db,
                ctx.file,
                owner,
                member_index,
            )?)
        };
        let class_params = vlie_hir_queries::class_type_params(ctx.db, ctx.view, owner);
        let class_refs: Vec<(&str, u16)> = class_params
            .iter()
            .enumerate()
            .filter_map(|(i, tp)| u16::try_from(i).ok().map(|idx| (tp.name.as_str(), idx)))
            .collect();
        let method_names: Vec<(&str, u16)> = signature
            .type_params
            .iter()
            .enumerate()
            .filter_map(|(i, (name, _))| u16::try_from(i).ok().map(|idx| (name.as_str(), idx)))
            .collect();
        let resolve_declared = |r: &TypeRef| -> Type<'db> {
            match (&scope, method_owner) {
                // A source member's signature names each class as the
                // consuming file sees it, a versioned overlay's included.
                (Scope::Source(fim), Some(m_owner)) => {
                    vlie_inference_receiver_lookup::visible_type_closure::consumer_visible_type(
                        ctx,
                        fim.file,
                        resolve_type_ref_with_type_params(
                            ctx.db,
                            fim,
                            r,
                            &method_names,
                            m_owner,
                            Some((class_refs.as_slice(), owner)),
                        ),
                    )
                }
                (Scope::Source(fim), None) => vlie_inference_receiver_lookup::visible_type_closure::consumer_visible_type(
                    ctx,
                    fim.file,
                    resolve_type_ref_with_owner(ctx.db, fim, r, Some(owner)),
                ),
                // A generic method of a local or anonymous class names its
                // own type variables first, then what the class's member
                // signatures see: its own type variables and members, and the
                // local classes and type variables of the body it sits in, so
                // `<X> X first(A<X> a)` in a local class finds the sibling
                // local class `A` (ADR-0700).
                (Scope::Body, Some(m_owner)) => {
                    let scope = |name: &str| {
                        vlie_inference_type_attribution::member_type_projection::body_class_signature_type_name(ctx, owner, name)
                    };
                    vlie_inference_context::context::resolve_type_ref_with_type_params_scoped(
                        ctx.db,
                        ctx.fim(),
                        r,
                        &method_names,
                        m_owner,
                        None,
                        Some(&scope),
                    )
                }
                (Scope::Body, None) => {
                    vlie_inference_type_attribution::member_type_projection::resolve_body_class_signature_type(ctx, owner, r)
                }
                (Scope::ClassFile, Some(m_owner)) => resolve_type_ref_with_type_params(
                    ctx.db,
                    ctx.fim(),
                    r,
                    &method_names,
                    m_owner,
                    Some((class_refs.as_slice(), owner)),
                ),
                (Scope::ClassFile, None) => {
                    resolve_type_ref_with_owner(ctx.db, ctx.fim(), r, Some(owner))
                }
            }
        };
        // Another compilation's source member reads, in this compilation,
        // with the platform classes this compilation reads in place of its
        // workspace names.
        let resolve = |r: &TypeRef| -> Type<'db> {
            if let Some(inferred) =
                vlie_inference_receiver_lookup::property_declarations::omitted_member_type(
                    ctx,
                    owner,
                    member_index,
                    r,
                )
            {
                return inferred;
            }
            let declared = resolve_declared(r);
            let kotlin_source = match &scope {
                Scope::Source(fim) => fim.language.is_kotlin(),
                Scope::Body => ctx.fim().language.is_kotlin(),
                Scope::ClassFile => false,
            };
            if kotlin_source {
                vlie_type_views::platform_reading::canonicalize_identities_in_view(
                    ctx.db, ctx.view, declared,
                )
            } else {
                vlie_inference_context::context::canonicalize_type_in_view(
                    ctx.db, ctx.view, declared,
                )
            }
        };
        let result = match &signature.ret {
            Some(r) => CandidateResult::declared(resolve(r)),
            None if signature.constructor => CandidateResult::declared(ctx.unit_type()),
            // A class file's member always states its return type, `void`
            // included, so one without came from Kotlin `@Metadata` alone, an
            // `@InlineOnly` function with no method to read: unknown.
            None if matches!(scope, Scope::ClassFile) => {
                CandidateResult::declared(Type::new_error(ctx.db))
            }
            // A Kotlin function with an expression body has its body's type;
            // one whose type can't be inferred, as a recursive one, is
            // unknown and never `void`.
            None if signature.expression_body => expression_body_result(ctx, owner, member_index)
                .unwrap_or_else(|| CandidateResult::declared(Type::new_error(ctx.db))),
            None => CandidateResult::declared(ctx.unit_type()),
        };
        let member = MemberId {
            owner,
            index: member_index,
        };
        let result = ChangedSignatures::of_method(ctx, member)
            .and_then(|changed| changed.result)
            .map_or(result, |ty| {
                CandidateResult::declared(ChangedSignatures::seen_by_caller(ctx, member, ty))
            });
        Some(build(&signature, method_owner, &resolve, result))
    }

    /// The top-level function at `item_index` of `file`, as a static method
    /// of its file's facade when `facade` holds: an extension's receiver
    /// first, then the declared parameters.
    fn top_level(
        ctx: &InferenceContext<'db>,
        file: vlie_core::FileId,
        item_index: u32,
        facade: bool,
    ) -> Option<Self> {
        let sf = ctx.db.lookup_file(file)?;
        let vlie_item_tree::Item::Function(f) =
            ctx.declarations(sf).items.get(item_index as usize)?
        else {
            return None;
        };
        let mut signature = source_signature(f);
        if facade && let Some(receiver) = &f.receiver_type {
            signature.params.insert(0, receiver.clone());
        }
        let fim = vlie_name_resolution::file_import_map(ctx.db, sf);
        let method_owner = (!signature.type_params.is_empty()).then(|| {
            vlie_declaration_index::source_method_type_param_owner(
                ctx.db,
                file,
                &vlie_declaration_types::ItemLoc::top_level(item_index),
                0,
                &signature.name,
            )
        });
        let method_names: Vec<(&str, u16)> = signature
            .type_params
            .iter()
            .enumerate()
            .filter_map(|(i, (name, _))| u16::try_from(i).ok().map(|idx| (name.as_str(), idx)))
            .collect();
        let resolve = |r: &TypeRef| -> Type<'db> {
            let declared = match method_owner {
                Some(m_owner) => {
                    resolve_type_ref_with_type_params(ctx.db, &fim, r, &method_names, m_owner, None)
                }
                None => resolve_type_ref_impl(ctx.db, &fim, r),
            };
            vlie_inference_interface::body_inference_hooks::as_viewed(
                ctx.db, ctx.view, sf, declared,
            )
        };
        let result = match &signature.ret {
            Some(r) => CandidateResult::declared(resolve(r)),
            None if signature.expression_body => {
                let callee = FunctionLoc::of_member(
                    ctx.db,
                    file,
                    vlie_declaration_types::ItemLoc::top_level(item_index),
                    0,
                );
                CandidateResult::inferred(ctx, sf, callee)
            }
            None => CandidateResult::declared(ctx.unit_type()),
        };
        Some(Self {
            extended: f.receiver_type.as_ref().map(resolve),
            ..Self::finish(ctx, &signature, method_owner, &resolve, result)
        })
    }

    /// The extension property at `member_index` of `owner`, a class or a
    /// file's facade, its receiver as a parameter.
    fn extension_property(
        ctx: &InferenceContext<'db>,
        owner: TypeId<'db>,
        member_index: u32,
    ) -> Option<Self> {
        let decl = ctx.type_decl(owner);
        let source = crate::source_extension_property::source_property(ctx, owner, member_index);
        let body_members = vlie_hir_queries::local_or_anon_members(ctx.db, owner);
        let local =
            body_members
                .as_ref()
                .and_then(|members| match members.get(member_index as usize)? {
                    vlie_item_tree::MemberItem::Property(property) => Some(property),
                    _ => None,
                });
        let property = source.as_ref().map(|(.., property)| *property).or(local);
        let (receiver, ty, type_params) = match property {
            Some(property) => (
                property.receiver_type.clone()?,
                property.type_ref.clone(),
                property
                    .type_params
                    .iter()
                    .map(|p| (p.name.to_string(), p.bounds.clone()))
                    .collect(),
            ),
            None => (
                decl.kotlin_receiver_type(member_index)?,
                Some(decl.kotlin_return_type(member_index)?),
                decl.kotlin_type_parameters(member_index)?
                    .into_iter()
                    .map(|p| (p.name.to_string(), p.bounds))
                    .collect::<Vec<_>>(),
            ),
        };
        let signature = DeclaredSignature {
            name: match property {
                Some(p) => p.name.to_string(),
                None => decl.member(ctx.db, member_index)?.name.to_string(),
            },
            params: vec![receiver],
            type_params,
            varargs: false,
            polymorphic_signature: false,
            ret: ty,
            throws: Vec::new(),
            constructor: false,
            expression_body: false,
        };
        let imports = source
            .as_ref()
            .map(|(file, ..)| vlie_name_resolution::file_import_map(ctx.db, *file));
        let imports = imports.as_deref().unwrap_or(ctx.fim());
        let own_owner = if signature.type_params.is_empty() {
            None
        } else {
            Some(match &source {
                Some((file, loc, index, _)) => {
                    vlie_declaration_index::source_method_type_param_owner(
                        ctx.db,
                        file.file_id(ctx.db),
                        loc,
                        *index,
                        &signature.name,
                    )
                }
                None => vlie_hir_queries::method_type_param_owner(
                    ctx.db,
                    ctx.file,
                    owner,
                    member_index,
                )?,
            })
        };
        let names: Vec<(&str, u16)> = signature
            .type_params
            .iter()
            .enumerate()
            .filter_map(|(i, (name, _))| u16::try_from(i).ok().map(|idx| (name.as_str(), idx)))
            .collect();
        let class = (!decl.is_kotlin_file_facade(ctx.db)).then_some(owner);
        let class_params = class
            .map(|class| vlie_hir_queries::class_type_params(ctx.db, ctx.view, class))
            .unwrap_or_default();
        let class_names: Vec<(&str, u16)> = class_params
            .iter()
            .enumerate()
            .filter_map(|(i, p)| u16::try_from(i).ok().map(|idx| (p.name.as_str(), idx)))
            .collect();
        let resolve = |r: &TypeRef| {
            let ty = if local.is_some() {
                let scope = |name: &str| {
                    vlie_inference_type_attribution::member_type_projection::body_class_signature_type_name(ctx, owner, name)
                };
                vlie_inference_context::context::resolve_type_ref_with_type_params_scoped(
                    ctx.db,
                    ctx.fim(),
                    r,
                    &names,
                    own_owner.unwrap_or(owner),
                    None,
                    Some(&scope),
                )
            } else {
                match own_owner {
                    Some(own) => resolve_type_ref_with_type_params(
                        ctx.db,
                        imports,
                        r,
                        &names,
                        own,
                        class.map(|class| (class_names.as_slice(), class)),
                    ),
                    None => resolve_type_ref_with_owner(ctx.db, imports, r, class),
                }
            };
            if source.is_some() || local.is_some() {
                vlie_type_views::platform_reading::canonicalize_identities_in_view(
                    ctx.db, ctx.view, ty,
                )
            } else {
                vlie_inference_context::context::canonicalize_type_in_view(ctx.db, ctx.view, ty)
            }
        };
        // An omitted type is a result only the chosen property's reader
        // depends on, as a function's is.
        let result = match (&signature.ret, &source) {
            (Some(ty), _) => Some(CandidateResult::declared(resolve(ty))),
            (None, Some((file, loc, index, property))) => {
                vlie_inference_type_attribution::property_typing_body::declared_typing_body(
                    ctx, *file, loc, *index, property,
                )
                .map(|body| CandidateResult::inferred(ctx, *file, body))
            }
            (None, None) => local.and_then(|p| {
                match vlie_inference_member_attribution::property_cycles::body_class_property_source(
                    ctx, owner, p,
                )? {
                    BodyClassType::Written(ty) => Some(CandidateResult::declared(ty)),
                    BodyClassType::Inferred(body) => {
                        let file = ctx.db.lookup_file(ctx.func.file(ctx.db))?;
                        Some(CandidateResult::inferred(ctx, file, body))
                    }
                }
            }),
        }
        .unwrap_or_else(|| CandidateResult::declared(Type::new_error(ctx.db)));
        Some(Self::finish(ctx, &signature, own_owner, &resolve, result))
    }

    /// Gives the parameters of `member` the types that a signature change
    /// gives them.
    fn change_parameters(&mut self, ctx: &InferenceContext<'db>, member: MemberId<'db>) {
        let Some(changed) = ChangedSignatures::of_method(ctx, member) else {
            return;
        };
        self.varargs = changed.variadic.unwrap_or(self.varargs);
        let last = self.params.len().saturating_sub(1);
        for (index, (param, new)) in self.params.iter_mut().zip(&changed.parameters).enumerate() {
            if let Some(ty) = *new {
                *param = parameter_seen_by_caller(ctx, member, ty, self.varargs && index == last);
            }
        }
    }

    /// The declaration of `signature`, its types resolved by `resolve`.
    fn finish(
        ctx: &InferenceContext<'db>,
        signature: &DeclaredSignature,
        method_owner: Option<TypeId<'db>>,
        resolve: &dyn Fn(&TypeRef) -> Type<'db>,
        result: CandidateResult<'db>,
    ) -> Self {
        let type_params = method_owner.map(|owner| OwnTypeParams {
            owner,
            names: signature
                .type_params
                .iter()
                .map(|(name, _)| SmolStr::new(name))
                .collect(),
            bounds: signature
                .type_params
                .iter()
                .map(|(_, bounds)| {
                    bounds
                        .iter()
                        .flat_map(|b| match b {
                            TypeRef::Intersection(parts) => &parts[..],
                            other => std::slice::from_ref(other),
                        })
                        .map(resolve)
                        .collect()
                })
                .collect(),
            rigid_params: None,
        });
        // Kotlin reads a variable-arity parameter's array as an array class,
        // where a call takes it apart into its elements.
        let mut params: Vec<Type<'db>> = signature.params.iter().map(resolve).collect();
        if signature.varargs
            && let (Some(TypeRef::Array { .. }), Some(last)) = (
                signature.params.last().map(TypeRef::unannotated),
                params.last_mut(),
            )
        {
            *last = vlie_type_views::kotlin_view::vararg_array(ctx.db, ctx.view, *last);
        }
        Declared {
            method_name: SmolStr::new(&signature.name),
            type_params,
            params,
            result,
            varargs: signature.varargs,
            polymorphic_signature: signature.polymorphic_signature,
            throws: throws_type_params(signature),
            thrown: signature.throws.iter().map(resolve).collect(),
            extended: None,
        }
    }
}

/// Operations on [`vlie_inference_context::state::Site`].
pub trait SiteOps<'db>: Sized {
    /// The site of a member extension of `owner` whose dispatch receiver has
    /// the type `whole`; as declared when that type has no such member.
    fn dispatched(ctx: &InferenceContext<'db>, whole: Type<'db>, owner: TypeId<'db>) -> Self;
}

impl<'db> SiteOps<'db> for vlie_inference_context::state::Site<'db> {
    /// The site of a member extension of `owner` whose dispatch receiver has
    /// the type `whole`; as declared when that type has no such member.
    fn dispatched(ctx: &InferenceContext<'db>, whole: Type<'db>, owner: TypeId<'db>) -> Self {
        vlie_inference_receiver_lookup::receiver_scope::class_with_members_of(ctx, whole, owner)
            .map_or(Self::Declared, |ty| {
                Self::Receiver(Receiver {
                    ty,
                    whole,
                    written: Some(whole),
                })
            })
    }
}

/// The declared return type of the method at `member_index` of `owner`,
/// resolved with the method's own type parameters under their own owner ahead
/// of `owner`'s class type parameters (JLS 6.4.1). Returns `None` when the
/// member is not a method (for example a field, property, constructor, or enum
/// constant) or its declaration cannot be read.
pub fn declared_method_return<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Type<'db>> {
    Declared::member_result(ctx, owner, member_index).map(|result| result.read(ctx))
}
