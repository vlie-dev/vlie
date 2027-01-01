// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The candidate of an invocation (JLS 15.12.2): one value per potentially
//! applicable method, built once from the declaration queries whatever
//! declares the method, a source file, a class file or a Kotlin declaration
//! through its JVM projection (ADR-0704, ADR-0679). Selection, invocation
//! inference and the checks of a call read only this value, so a call gets
//! the same diagnostics and type whichever origin declares its method.

use super::property::BodyClassType;
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_def::TypeRef;
use vlie_hir::{FunctionLoc, MemberId};
use vlie_resolve::{FileImportMap, ResolvedName};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::ChangedSignatures;
use crate::context::{
    InferenceContext, resolve_type_ref_impl, resolve_type_ref_with_owner,
    resolve_type_ref_with_type_params,
};
use crate::member_parameters::{DeclaredSignature, declared_signature, source_signature};

use super::overload::ClsSubst;

/// The receiver of a call through an expression or a type, as the class
/// whose member is looked up sees it.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Receiver<'db> {
    /// The receiver's type, whose arguments the member's declaring class
    /// takes, through the supertype chain when that class is an ancestor.
    pub(super) ty: Type<'db>,
    /// The receiver's type where the member search started, which a
    /// self-typed result (`SELF` of `X<SELF extends X<SELF>>` reached through
    /// `X<?>`) names.
    pub(super) whole: Type<'db>,
    /// The receiver's type as the call writes it, which decides whether the
    /// member is reached through a raw type (JLS 4.8); `None` when unknown.
    pub(super) written: Option<Type<'db>>,
}

impl<'db> Receiver<'db> {
    /// A receiver whose type is the one the call writes.
    pub(super) fn written(ty: Type<'db>) -> Self {
        Self {
            ty,
            whole: ty,
            written: Some(ty),
        }
    }
}

/// How a call reaches its method, which decides what the declaring class's
/// type variables stand for in the candidate.
#[derive(Copy, Clone, Debug)]
pub(crate) enum Site<'db> {
    /// As declared, the class's type variables left as they are.
    Declared,
    /// An unqualified call, through the enclosing class's view of the
    /// declaring class (JLS 15.12.1).
    ImplicitSelf,
    /// A call through a receiver.
    Receiver(Receiver<'db>),
}

impl<'db> Site<'db> {
    /// The site of a member extension of `owner` whose dispatch receiver has
    /// the type `whole`; as declared when that type has no such member.
    pub(super) fn dispatched(
        ctx: &InferenceContext<'db>,
        whole: Type<'db>,
        owner: TypeId<'db>,
    ) -> Self {
        super::receivers::class_with_members_of(ctx, whole, owner).map_or(Self::Declared, |ty| {
            Self::Receiver(Receiver {
                ty,
                whole,
                written: Some(whole),
            })
        })
    }
}

/// A method's own type parameters, as a candidate holds them.
#[derive(Clone, Debug)]
pub(super) struct OwnTypeParams<'db> {
    /// The owner of the type variables, keyed by the method's location
    /// (`vlie_def::method_type_param_owner`).
    pub(super) owner: TypeId<'db>,
    /// Each type parameter's name.
    pub(super) names: Box<[SmolStr]>,
    /// Each type parameter's declared bounds, substituted as the candidate's
    /// parameter types are, the method's own variables intact so an
    /// F-bounded parameter bounds itself.
    pub(super) bounds: Vec<Vec<Type<'db>>>,
    /// When `owner` is a synthetic combined owner (a JLS 15.9.3 diamond
    /// constructor combining the class's and constructor's type parameters),
    /// the real rigid `TypeKind::TypeParam` for each index so JLS 18.5.4
    /// `more_specific` reads its declared bounds without colliding with the
    /// other candidate's inference owner.
    pub(super) rigid_params: Option<Box<[Type<'db>]>>,
}

/// A candidate's result carries its origin through substitutions. Probing
/// it to type arguments or compare overloads must not add an edge to the
/// implicit-return graph. Only consuming the chosen result does that.
#[derive(Copy, Clone, Debug)]
pub(super) struct CandidateResult<'db> {
    ty: Type<'db>,
    /// The function whose implicit return type `ty` is, if it is one.
    implicit_return: Option<FunctionLoc<'db>>,
}

impl<'db> CandidateResult<'db> {
    /// A result its declaration states, or one a synthetic member has.
    pub(super) fn declared(ty: Type<'db>) -> Self {
        Self {
            ty,
            implicit_return: None,
        }
    }

    /// The result of the body `callee` of `file`, which declares no type.
    fn inferred(
        ctx: &InferenceContext<'db>,
        file: vlie_salsa::SourceFile,
        callee: FunctionLoc<'db>,
    ) -> Self {
        Self {
            ty: ctx
                .viewed_implicit_return_type(file, callee)
                .unwrap_or_else(|| Type::new_error(ctx.db)),
            implicit_return: Some(callee),
        }
    }

    /// Inspect a possible result before overload selection.
    pub(super) fn probe(self) -> Type<'db> {
        self.ty
    }

    /// The result type, recorded as used by the body under inference.
    pub(super) fn read(self, ctx: &InferenceContext<'db>) -> Type<'db> {
        if let Some(callee) = self.implicit_return {
            ctx.record_implicit_return(callee);
        }
        self.ty
    }

    /// The result with its type mapped by `f`, as substituting the
    /// candidate's type variables does: still the same function's result.
    pub(super) fn map(self, f: impl FnOnce(Type<'db>) -> Type<'db>) -> Self {
        Self {
            ty: f(self.ty),
            implicit_return: self.implicit_return,
        }
    }
}

/// One potentially applicable method of an invocation.
#[derive(Clone, Debug)]
pub(crate) struct Candidate<'db> {
    /// The method's identity and owner.
    pub(super) name: ResolvedName<'db>,
    /// The method's simple name, `<init>` for a constructor.
    pub(super) method_name: SmolStr,
    /// Its own type parameters; `None` when it declares none or is reached
    /// through a raw type, which erases them (JLS 4.8).
    pub(super) type_params: Option<OwnTypeParams<'db>>,
    /// Its formal parameter types, the declaring class's type variables
    /// substituted with the receiver's arguments after capture of the
    /// receiver (JLS 15.12.2.1, 5.1.10), its own left as variables. A
    /// variable-arity method's last type is its array type, or a Kotlin
    /// `vararg`'s element type in a Kotlin call.
    /// At a Kotlin library call with omitted defaults, only the supplied
    /// arguments' formal types appear here, in argument order.
    pub(crate) params: Vec<Type<'db>>,
    /// The declared arity and defaults of a Kotlin candidate whose formals
    /// in `params` are already projected into the call's argument order.
    pub(super) kotlin_mapping: Option<KotlinArgumentMapping<'db>>,
    /// Its result type, the declaring class's type variables substituted
    /// with the receiver's arguments projected upward, its own left as
    /// variables; `void` as [`TypeKind::Unit`], and the error type when the
    /// declaration doesn't say.
    pub(super) result: CandidateResult<'db>,
    /// Whether it is variable-arity: `ACC_VARARGS` for a class file, `...`
    /// for source, `vararg` for Kotlin.
    pub(super) varargs: bool,
    /// Java supplies the invocation descriptor at this call site (JLS 15.12.3).
    pub(super) polymorphic_signature: bool,
    /// The indices of its own type parameters its `throws` clause names
    /// (JLS 18.1.3).
    pub(super) throws: Vec<u16>,
    /// The types its `throws` clause names, substituted as its parameter
    /// types are.
    pub(super) thrown: Vec<Type<'db>>,
    /// Whether the code under inference may use it by its declared access
    /// (JLS 6.6).
    pub(super) accessible: bool,
    /// Whether it is abstract: declared so, or an interface method with no
    /// `default`, `static` or `private` body.
    pub(super) is_abstract: bool,
    /// The declaring class and the type arguments its type variables took,
    /// when the site substituted them.
    pub(super) cls_subst: Option<ClsSubst<'db>>,
    /// How the call's explicit type arguments fit its type parameters; one
    /// that doesn't fit makes it applicable in no phase (JLS 15.12.2.1); see
    /// [`super::java_call::with_explicit_type_args`].
    pub(super) type_arg_fit: TypeArgFit,
    /// The implicit receiver that dispatches a member extension of a generic
    /// class, whose type arguments the candidate's types name.
    pub(super) dispatch: Option<Type<'db>>,
    /// The type of the value the call passes as the receiver, when the call
    /// writes it nowhere, as an operator doesn't; an extension's receiver
    /// type is bounded by it.
    pub(super) called_on: Option<Type<'db>>,
    /// The receiver type a Kotlin extension function declares, substituted as
    /// its parameter types are; `None` for a function that extends nothing.
    pub(super) extended: Option<Type<'db>>,
}

/// How a call's explicit type arguments fit the candidate's type parameters.
/// Java checks their count and bounds in `Infer.rawInstantiate`; Kotlin
/// requires the declared count in `MapTypeArguments`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum TypeArgFit {
    /// They fit, the call writes none, or Java ignores the witnesses of
    /// a non-generic method.
    Fits,
    /// They are as many as its type parameters and fall outside their
    /// declared bounds, javac's `explicit.param.do.not.conform.to.bounds`.
    OutsideBounds,
    /// The written count differs from the declared type-parameter count.
    WrongCount,
}

/// The declaration facts used to rank a projected Kotlin candidate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct KotlinArgumentMapping<'db> {
    /// The number of defaulted parameters the call leaves unbound.
    pub(super) omitted_defaults: usize,
    /// Whether the original declaration has a vararg parameter.
    pub(super) varargs: bool,
    /// Substituted element type of the declaration's vararg parameter, when
    /// `varargs` is `true`.
    pub(super) vararg_element: Option<Type<'db>>,
    /// Formals in declaration order before projection, retained only when an
    /// opt-in lowering consumer needs the actual selected signature.
    pub(super) declaration_params: Option<Box<[Type<'db>]>>,
}

impl<'db> Candidate<'db> {
    /// The candidate `name` is, reached through `site`. `None` when `name`
    /// isn't a method, a constructor or a top-level function, or its
    /// declaration can't be read.
    pub(super) fn of(
        ctx: &InferenceContext<'db>,
        name: &ResolvedName<'db>,
        site: Site<'db>,
    ) -> Option<Self> {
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
    /// ([`super::receivers::Reached::site`]). `None` for anything else.
    pub(crate) fn extension_function(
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
                let (receiver, _) = super::call::declared_extension_receiver(ctx, name)?;
                let declared = Declared::member(ctx, owner, member_index, Some(&receiver))?;
                return Some(Self::from_declared(ctx, name, site, declared));
            }
            _ => return None,
        };
        let tree = ctx.declarations(ctx.db.lookup_file(file)?);
        let vlie_def::Item::Function(function) = tree.items.get(index as usize)? else {
            return None;
        };
        function.receiver_type.as_ref()?;
        let declared = Declared::top_level(ctx, file, index, true)?;
        Some(Self::from_declared(ctx, name, site, declared))
    }

    /// The extension function `name` that is a member of a class of type
    /// `dispatch` or of one of its supertypes, with its receiver as the
    /// first parameter.
    pub(super) fn member_extension_function(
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
        let (receiver, _) = super::call::declared_extension_receiver(ctx, name)?;
        let declared = Declared::member(ctx, owner, member_index, Some(&receiver))?;
        let site = Site::dispatched(ctx, dispatch, owner);
        Some(Self::from_declared(ctx, name, site, declared))
    }

    /// The extension property `name` as a function of its receiver, the
    /// candidate's one parameter, that gives the property's type. `None` for
    /// anything else.
    pub(super) fn extension_property(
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

    /// The operator function `name`, an extension found in scope, with its
    /// receiver as the first parameter (`Self::operator_function`).
    pub(super) fn operator_extension(
        ctx: &InferenceContext<'db>,
        name: &super::receivers::Reached<'db>,
    ) -> Option<Self> {
        if !name.is_dispatched() {
            return Self::operator_function(ctx, name);
        }
        super::operator_selection::is_operator(ctx, name)
            .then(|| Self::extension_function(ctx, name, name.site(ctx)))
            .flatten()
    }

    /// A Kotlin operator extension function found in scope, resolving its
    /// receiver as the first parameter so every operand constrains the same
    /// generic types.
    fn operator_function(ctx: &InferenceContext<'db>, name: &ResolvedName<'db>) -> Option<Self> {
        use vlie_def::{Item, MemberItem, Modifiers, Visibility};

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
            let item = vlie_def::class_item_for_fqn(tree, &owner.fqn(ctx.db))?;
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
    pub(super) fn new_overload(
        ctx: &InferenceContext<'db>,
        overload: &crate::NewOverload<'db>,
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
        let java = super::flow::is_java(ctx);
        let (implicit_self, receiver) = match site {
            Site::ImplicitSelf => (true, None),
            Site::Receiver(r) => (false, Some(r)),
            Site::Declared => (false, None),
        };
        let dispatch = receiver
            .filter(|_| declared.extended.is_some())
            .map(|receiver| receiver.whole);
        let raw = super::overload::is_erased_by_raw_type(
            ctx,
            name,
            implicit_self,
            receiver.and_then(|r| r.written),
        );
        let accessible = super::overload::member_accessible(ctx, name);
        let is_abstract = super::overload::is_abstract_member(ctx, name);
        if raw {
            return Candidate {
                name: name.clone(),
                method_name: declared.method_name,
                type_params: None,
                params: declared
                    .params
                    .into_iter()
                    .map(|p| super::overload::erasure(ctx, p))
                    .collect(),
                kotlin_mapping: None,
                result: declared.result.map(|t| super::overload::erasure(ctx, t)),
                varargs: declared.varargs,
                polymorphic_signature: java && declared.polymorphic_signature,
                throws: Vec::new(),
                thrown: declared
                    .thrown
                    .into_iter()
                    .map(|t| super::overload::erasure(ctx, t))
                    .collect(),
                accessible,
                is_abstract,
                cls_subst: None,
                type_arg_fit: TypeArgFit::Fits,
                called_on: None,
                dispatch,
                extended: declared.extended.map(|t| super::overload::erasure(ctx, t)),
            };
        }
        // The declaring class's type variables in the formal types: through
        // the enclosing class's own parameterization for an unqualified call
        // (JLS 15.12.1), through the receiver's arguments, the receiver
        // capture-converted first, for a Java call through a receiver (JLS
        // 15.12.2.2), so `add(1)` on a `List<? extends Number>` meets a
        // captured `E` and `add("x")` on a `List<Integer>` meets `Integer`.
        let cls_subst: Option<ClsSubst<'db>> = owner.and_then(|owner| match site {
            Site::ImplicitSelf => super::resolve::implicit_self_type_args_for_owner(ctx, owner)
                .map(|solved| (owner, solved)),
            Site::Receiver(r) if java => super::resolve::java_captured_type_args(ctx, owner, r.ty)
                .map(|solved| (owner, solved)),
            Site::Receiver(r) => owner_arguments(ctx, owner, r.ty).map(|args| {
                (
                    owner,
                    super::resolve::type_args_as_solved(ctx, owner, &args),
                )
            }),
            Site::Declared => None,
        });
        let substitute = |t: Type<'db>| match &cls_subst {
            Some((owner, solved)) => super::call::substitute_type_params(ctx, *owner, t, solved),
            None => t,
        };
        // A parameter, a type parameter's bound or a thrown type that names an
        // enclosing class's type parameter takes its argument from the
        // receiver's enclosing type.
        let enclosing = owner
            .zip(receiver)
            .map(|(owner, r)| super::resolve::EnclosingTypes::of(ctx, owner, r.ty))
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
            let captured = super::resolve::capture_kotlin_type(
                ctx,
                receiver.ty,
                vlie_types::CaptureSite::Receiver,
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
                && crate::infer::kotlin::recursive_receiver_capture(ctx.db, captured)
            {
                if bound.nullability(ctx.db) == Nullability::Nullable {
                    return crate::context::nullable_type(ctx.db, captured);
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

    /// The value `name` of the function type `ty`, whose call invokes it: an
    /// extension function type takes its receiver as the first argument.
    /// `None` when `ty` is no function type.
    pub(super) fn function_value(
        ctx: &InferenceContext<'db>,
        name: &ResolvedName<'db>,
        ty: Type<'db>,
    ) -> Option<Self> {
        let TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } = ty.kind(ctx.db)
        else {
            return None;
        };
        let mut params: Vec<Type<'db>> = receiver.iter().chain(params.iter()).copied().collect();
        // A `vararg` parameter is listed by the type of each argument.
        let vararg = super::kotlin_call::kt_candidate_params(ctx, name)
            .and_then(|params| params.iter().position(|param| param.is_vararg))
            .map(|index| index + usize::from(receiver.is_some()));
        if let Some(param) = vararg.and_then(|index| params.get_mut(index)) {
            *param = crate::kotlin_view::array_element(ctx.db, ctx.view, *param).unwrap_or(*param);
        }
        Some(Self {
            name: name.clone(),
            method_name: SmolStr::new_static("invoke"),
            type_params: None,
            varargs: vararg.is_some_and(|index| index + 1 == params.len()),
            params,
            kotlin_mapping: None,
            result: CandidateResult::declared(*ret),
            polymorphic_signature: false,
            throws: Vec::new(),
            thrown: Vec::new(),
            accessible: true,
            is_abstract: false,
            cls_subst: None,
            type_arg_fit: TypeArgFit::Fits,
            called_on: None,
            dispatch: None,
            extended: None,
        })
    }

    /// Whether the method declares type parameters of its own and isn't
    /// reached through a raw type.
    pub(super) fn is_generic(&self) -> bool {
        self.type_params.is_some()
    }

    /// Whether the call's explicit type arguments fit the method, so that it
    /// can apply in some phase.
    pub(super) fn type_args_fit(&self) -> bool {
        self.type_arg_fit == TypeArgFit::Fits
    }

    /// Whether the method comes from a library, with or without Kotlin metadata.
    pub(super) fn declared_in_class_file(&self, ctx: &InferenceContext<'db>) -> bool {
        match &self.name {
            ResolvedName::Member { owner, .. }
            | ResolvedName::Extension {
                receiver: owner, ..
            } => matches!(owner.origin(ctx.db), DeclOrigin::Bytecode),
            _ => false,
        }
    }

    /// Whether a class-file signature lacks its Kotlin declaration types.
    /// A JVM signature alone can erase information Kotlin inference needs.
    pub(super) fn has_erased_generic_signature(&self, ctx: &InferenceContext<'db>) -> bool {
        let (owner, member_index) = match &self.name {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } => (*owner, *member_index),
            _ => return false,
        };
        if !matches!(owner.origin(ctx.db), DeclOrigin::Bytecode) {
            return false;
        }
        let decl = ctx.type_decl(owner);
        decl.kotlin_type_parameters(member_index).is_none()
            || decl.kotlin_value_parameters(member_index).is_none()
            || decl.kotlin_return_type(member_index).is_none()
    }

    /// The owner of its own type parameters and how many it declares.
    pub(super) fn own_type_params(&self) -> Option<(TypeId<'db>, usize)> {
        self.type_params
            .as_ref()
            .map(|own| (own.owner, own.names.len()))
    }

    /// The fixed-arity count of parameters the method requires.
    pub(super) fn fixed_arity(&self) -> usize {
        if self.varargs {
            self.params.len().saturating_sub(1)
        } else {
            self.params.len()
        }
    }

    /// Whether a call of `arg_count` arguments can invoke the method by its
    /// arity (JLS 15.12.2.1): a variable-arity method takes any count from
    /// its fixed arity up.
    pub(crate) fn takes_arity(&self, arg_count: usize) -> bool {
        if self.varargs {
            arg_count >= self.fixed_arity()
        } else {
            arg_count == self.params.len()
        }
    }
}

/// The type arguments `receiver` gives the class `owner`, through its
/// supertype chain when `owner` is an ancestor; `None` when it gives none.
fn owner_arguments<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    receiver: Type<'db>,
) -> Option<Vec<TypeArg<'db>>> {
    let args = match receiver.kind(ctx.db) {
        TypeKind::Applied { base, args, .. } if *base == owner => args.to_vec(),
        TypeKind::Applied { .. } => {
            crate::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver)
                .iter()
                .find_map(|s| match s.kind(ctx.db) {
                    TypeKind::Applied { base, args, .. } if *base == owner => Some(args.to_vec()),
                    _ => None,
                })?
        }
        _ => return None,
    };
    (!args.is_empty()).then_some(args)
}

/// The result type of a method of `owner` declared `declared`, called
/// through `receiver`: the class's type variables take the receiver's
/// arguments, a wildcard one projected upward, so `EnumSet<?>.iterator()` is
/// an `Iterator<Enum<?>>`. A bare self-bounded type variable whose argument
/// is `?` stands for the receiver itself, so AssertJ's `SELF`-returning
/// methods keep a chain on the receiver's own class.
fn receiver_result<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    declared: Type<'db>,
    receiver: Receiver<'db>,
) -> Type<'db> {
    let Some(args) = owner_arguments(ctx, owner, receiver.ty) else {
        return declared;
    };
    if let TypeKind::TypeParam {
        owner: ret_owner,
        index,
    } = declared.kind(ctx.db)
        && *ret_owner == owner
        && matches!(args.get(usize::from(*index)), Some(TypeArg::Star))
        && super::call::is_self_bounded_type_param(ctx, owner, *index)
    {
        return Type::new(
            ctx.db,
            receiver.whole.kind(ctx.db).clone(),
            Nullability::NotNull,
        );
    }
    let solved = super::resolve::type_args_as_solved(ctx, owner, &args);
    let projected = super::resolve::project_wildcard_args(ctx, owner, declared, &args);
    super::call::substitute_type_params(ctx, owner, projected, &solved)
}

/// A method's declaration, its types resolved in the scope that declares
/// them, before any site substitutes the declaring class's type variables.
struct Declared<'db> {
    method_name: SmolStr,
    type_params: Option<OwnTypeParams<'db>>,
    params: Vec<Type<'db>>,
    result: CandidateResult<'db>,
    varargs: bool,
    polymorphic_signature: bool,
    throws: Vec<u16>,
    thrown: Vec<Type<'db>>,
    /// The receiver type a Kotlin extension function declares.
    extended: Option<Type<'db>>,
}

/// Where a declaration's type names resolve.
enum Scope<'db> {
    /// A source class's member, in its declaring file.
    Source(Arc<FileImportMap<'db>>),
    /// A class file's member, whose names are qualified.
    ClassFile,
    /// A local or anonymous class's member, in the class's body scope.
    Body,
}

/// The declared return type of the method at `member_index` of `owner`,
/// resolved with the method's own type parameters under their own owner ahead
/// of `owner`'s class type parameters (JLS 6.4.1). Returns `None` when the
/// member is not a method (for example a field, property, constructor, or enum
/// constant) or its declaration cannot be read.
pub(super) fn declared_method_return<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Type<'db>> {
    Declared::member_result(ctx, owner, member_index).map(|result| result.read(ctx))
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
            ResolvedName::TopLevelFn { file, item_index } => {
                Self::top_level(ctx, *file, *item_index, super::flow::is_java(ctx))
            }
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
                if !super::flow::is_java(ctx) && !signature.constructor {
                    let name = ResolvedName::Member {
                        owner,
                        member_index,
                    };
                    declared.extended = super::call::declared_extension_receiver(ctx, &name)
                        .map(|(receiver, _)| resolve(&receiver));
                }
                if extension_receiver.is_none() {
                    let mut enhanced_ret =
                        signature.ret.is_some().then_some(declared.result.probe());
                    crate::java_nullability::enhance_java_member_signature(
                        ctx,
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
            crate::java_nullability::enhance_java_member_signature(
                ctx,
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
            DeclOrigin::Source(file) => Scope::Source(vlie_resolve::file_import_map(
                ctx.db,
                ctx.db.lookup_file(file)?,
            )),
            DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. } => Scope::Body,
            DeclOrigin::Bytecode => Scope::ClassFile,
            DeclOrigin::Error if vlie_def::is_kotlin_builtin(owner.fqn_ref(ctx.db)) => {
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
            Some(vlie_hir::method_type_param_owner(
                ctx.db,
                ctx.file,
                owner,
                member_index,
            )?)
        };
        let class_params = vlie_hir::class_type_params(ctx.db, ctx.view, owner);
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
                (Scope::Source(fim), Some(m_owner)) => super::resolve::consumer_visible_type(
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
                ),
                (Scope::Source(fim), None) => super::resolve::consumer_visible_type(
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
                        super::resolve::body_class_signature_type_name(ctx, owner, name)
                    };
                    crate::context::resolve_type_ref_with_type_params_scoped(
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
                    super::resolve::resolve_body_class_signature_type(ctx, owner, r)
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
                super::property::omitted_member_type(ctx, owner, member_index, r)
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
                crate::platform_reading::canonicalize_identities_in_view(ctx.db, ctx.view, declared)
            } else {
                crate::context::canonicalize_type_in_view(ctx.db, ctx.view, declared)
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
        file: vlie_common::FileId,
        item_index: u32,
        facade: bool,
    ) -> Option<Self> {
        let sf = ctx.db.lookup_file(file)?;
        let vlie_def::Item::Function(f) = ctx.declarations(sf).items.get(item_index as usize)?
        else {
            return None;
        };
        let mut signature = source_signature(f);
        if facade && let Some(receiver) = &f.receiver_type {
            signature.params.insert(0, receiver.clone());
        }
        let fim = vlie_resolve::file_import_map(ctx.db, sf);
        let method_owner = (!signature.type_params.is_empty()).then(|| {
            vlie_def::source_method_type_param_owner(
                ctx.db,
                file,
                &vlie_def::ItemLoc::top_level(item_index),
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
            crate::as_viewed(ctx.db, ctx.view, sf, declared)
        };
        let result = match &signature.ret {
            Some(r) => CandidateResult::declared(resolve(r)),
            None if signature.expression_body => {
                let callee = FunctionLoc::of_member(
                    ctx.db,
                    file,
                    vlie_def::ItemLoc::top_level(item_index),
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
        let source = super::extension_property::source_property(ctx, owner, member_index);
        let body_members = vlie_hir::local_or_anon_members(ctx.db, owner);
        let local =
            body_members
                .as_ref()
                .and_then(|members| match members.get(member_index as usize)? {
                    vlie_def::MemberItem::Property(property) => Some(property),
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
            .map(|(file, ..)| vlie_resolve::file_import_map(ctx.db, *file));
        let imports = imports.as_deref().unwrap_or(ctx.fim());
        let own_owner = if signature.type_params.is_empty() {
            None
        } else {
            Some(match &source {
                Some((file, loc, index, _)) => vlie_def::source_method_type_param_owner(
                    ctx.db,
                    file.file_id(ctx.db),
                    loc,
                    *index,
                    &signature.name,
                ),
                None => vlie_hir::method_type_param_owner(ctx.db, ctx.file, owner, member_index)?,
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
            .map(|class| vlie_hir::class_type_params(ctx.db, ctx.view, class))
            .unwrap_or_default();
        let class_names: Vec<(&str, u16)> = class_params
            .iter()
            .enumerate()
            .filter_map(|(i, p)| u16::try_from(i).ok().map(|idx| (p.name.as_str(), idx)))
            .collect();
        let resolve = |r: &TypeRef| {
            let ty = if local.is_some() {
                let scope =
                    |name: &str| super::resolve::body_class_signature_type_name(ctx, owner, name);
                crate::context::resolve_type_ref_with_type_params_scoped(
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
                crate::platform_reading::canonicalize_identities_in_view(ctx.db, ctx.view, ty)
            } else {
                crate::context::canonicalize_type_in_view(ctx.db, ctx.view, ty)
            }
        };
        // An omitted type is a result only the chosen property's reader
        // depends on, as a function's is.
        let result =
            match (&signature.ret, &source) {
                (Some(ty), _) => Some(CandidateResult::declared(resolve(ty))),
                (None, Some((file, loc, index, property))) => {
                    super::property::declared_typing_body(ctx, *file, loc, *index, property)
                        .map(|body| CandidateResult::inferred(ctx, *file, body))
                }
                (None, None) => local.and_then(|p| {
                    match super::property::body_class_property_source(ctx, owner, p)? {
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
            *last = crate::kotlin_view::vararg_array(ctx.db, ctx.view, *last);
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

/// `ty`, a parameter type that a signature change gives `member`, as a call
/// reads it, `variadic` for the array of a variable-arity one.
fn parameter_seen_by_caller<'db>(
    ctx: &InferenceContext<'db>,
    member: MemberId<'db>,
    ty: Type<'db>,
    variadic: bool,
) -> Type<'db> {
    let ty = ChangedSignatures::seen_by_caller(ctx, member, ty);
    if variadic {
        crate::kotlin_view::vararg_array(ctx.db, ctx.view, ty)
    } else {
        ty
    }
}

/// The inferred result of a source method, with its declaring function.
pub(super) fn expression_body_result<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<CandidateResult<'db>> {
    let member = vlie_hir::MemberId {
        owner,
        index: member_index,
    };
    let callee = crate::member_function(ctx.db, ctx.view, member)?;
    let sf = ctx.db.lookup_file(callee.file(ctx.db))?;
    Some(CandidateResult::inferred(ctx, sf, callee))
}

/// The bare names in the `throws` clause of `signature`, among them each type
/// variable it throws.
fn thrown_names(signature: &DeclaredSignature) -> impl Iterator<Item = &str> {
    signature
        .throws
        .iter()
        .filter_map(|t| match t.unannotated() {
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                ..
            } if qualifier.is_empty() && type_args.is_empty() => Some(name.as_str()),
            TypeRef::TypeVariable { name, .. } => Some(name.as_str()),
            _ => None,
        })
}

/// The indices of `class_params`, the type parameters of `class`, that a
/// member's `throws` clause names, when `class` reaches this compilation as a
/// class file; none for a class the compilation reads from source, its own or
/// one on its source path, and none in Kotlin, which has no `throws` bound.
///
/// JLS 18.1.3 gives the `throws` bound only to a type parameter of the
/// invoked method, so a diamond's class parameter never takes it. javac
/// follows that for a source declaration (`MemberEnter` marks a variable the
/// method itself declares), but its class reader marks every variable a
/// member's signature throws, the class's included. A diamond of a class
/// from a jar or another module then infers `RuntimeException` where the
/// same source in one compilation infers `Exception`.
pub(super) fn class_file_thrown_params<'db>(
    ctx: &InferenceContext<'db>,
    class: TypeId<'db>,
    class_params: &[vlie_def::TypeParamDecl],
) -> Vec<u16> {
    // A thrown type variable is a subtype of `Throwable` (JLS 8.4.6), so it
    // has a bound, which most class parameters don't.
    if !super::flow::is_java(ctx) || class_params.iter().all(|p| p.bounds.is_empty()) {
        return Vec::new();
    }
    let class_file = match class.origin(ctx.db) {
        DeclOrigin::Bytecode => true,
        DeclOrigin::Source(file) => !vlie_def::reads_from_source(ctx.db, ctx.file, file),
        _ => false,
    };
    if !class_file {
        return Vec::new();
    }
    let mut thrown = vec![false; class_params.len()];
    let mut remaining = class_params.len();
    for member in ctx.type_decl(class).members(ctx.db).iter() {
        if !matches!(
            member.kind,
            vlie_def::MemberDeclKind::Method { .. } | vlie_def::MemberDeclKind::Constructor { .. }
        ) {
            continue;
        }
        let Some(signature) = declared_signature(ctx.db, ctx.view, class, member.member_index)
        else {
            continue;
        };
        for name in thrown_names(&signature) {
            // A type parameter of the member shadows the class's (JLS 6.4.1).
            if signature.type_params.iter().any(|(own, _)| own == name) {
                continue;
            }
            if let Some(index) = class_params.iter().position(|p| p.name.as_str() == name)
                && !thrown[index]
            {
                thrown[index] = true;
                remaining -= 1;
                if remaining == 0 {
                    break;
                }
            }
        }
        if remaining == 0 {
            break;
        }
    }
    thrown
        .into_iter()
        .enumerate()
        .filter_map(|(i, t)| t.then(|| u16::try_from(i).ok()).flatten())
        .collect()
}

/// The indices of the type parameters of `signature` its `throws` clause
/// names (JLS 18.1.3), a source file writing the bare name and a class file
/// a type variable.
fn throws_type_params(signature: &DeclaredSignature) -> Vec<u16> {
    let named: Vec<&str> = thrown_names(signature).collect();
    signature
        .type_params
        .iter()
        .enumerate()
        .filter(|(_, (name, _))| named.contains(&name.as_str()))
        .filter_map(|(i, _)| u16::try_from(i).ok())
        .collect()
}

#[cfg(test)]
mod argument_mapping_tests {
    use super::*;

    #[test]
    fn kotlin_argument_mapping_equality_keeps_declaration_facts() {
        let db = vlie_salsa::TestDb::default();
        let db = db.db();
        let ty = Type::new_unit(db);
        let mapping = KotlinArgumentMapping {
            omitted_defaults: 1,
            varargs: true,
            vararg_element: Some(ty),
            declaration_params: None,
        };
        let recorded = KotlinArgumentMapping {
            declaration_params: Some(Box::new([ty])),
            ..mapping.clone()
        };
        assert_ne!(mapping, recorded);

        let different_declaration = KotlinArgumentMapping {
            declaration_params: Some(Box::new([Type::new_error(db)])),
            ..recorded.clone()
        };
        assert_ne!(recorded, different_declaration);
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;
    use vlie_types::{TypeArg, TypeKind};

    #[test]
    fn inner_class_generic_method_substitutes_enclosing_type_param_in_result() {
        let (mut db, sf) = TestDb::single_java(
            "class Pair<A, B> {}
             class Outer<T> {
                 class Inner {
                     <U> Pair<T, U> make(U u) { return null; }
                 }
             }
             class Use {
                 void f(Outer<String>.Inner inner) {
                     Pair<String, Integer> p = inner.make(1);
                     var inferred = inner.make(1);
                 }
             }",
        );
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public final class String {}");
        db.add_java("package java.lang; public abstract class Number {}");
        db.add_java("package java.lang; public final class Integer extends Number {}");
        db.seal_workspace();

        let tree = vlie_def::queries::item_tree(db.db(), sf);
        let func = vlie_hir::file_functions(db.db(), sf)
            .into_iter()
            .find(|&f| {
                f.function_item(db.db(), tree)
                    .is_some_and(|i| i.name.as_str() == "f")
            })
            .expect("Use.f");
        let body = vlie_hir::function_body(db.db(), func);
        let inference = crate::inference_cyclic(db.db(), func);
        assert!(
            inference.diagnostics.is_empty(),
            "unexpected diagnostics: {:?}",
            inference.diagnostics
        );
        let binding = body
            .body
            .bindings
            .iter()
            .find_map(|(id, b)| (b.name.as_str() == "inferred").then_some(id))
            .expect("inferred binding");
        let ty = inference.binding_types.get(binding).expect("inferred type");
        let string_id = vlie_def::workspace_type_index(db.db()).lookup("java.lang", "String")[0];
        let integer_id = vlie_def::workspace_type_index(db.db()).lookup("java.lang", "Integer")[0];
        let TypeKind::Applied { args, .. } = ty.kind(db.db()) else {
            panic!("expected Pair<String, Integer>, got {ty:?}");
        };
        assert_eq!(args.len(), 2, "expected 2 type args, got {args:?}");
        assert!(
            matches!(
                args[0],
                TypeArg::Invariant(t)
                    if matches!(t.kind(db.db()), TypeKind::Applied { base, .. } if *base == string_id)
            ),
            "expected first type arg String, got {:?}",
            args[0]
        );
        assert!(
            matches!(
                args[1],
                TypeArg::Invariant(t)
                    if matches!(t.kind(db.db()), TypeKind::Applied { base, .. } if *base == integer_id)
            ),
            "expected second type arg Integer, got {:?}",
            args[1]
        );
    }
}
