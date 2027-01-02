// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pure state records stored in `crate::context::InferenceContext` and shared across walk crates.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_hir_queries::{
    BindingId, DefId, ExprId, FunctionLoc, InferenceResult, MemberId, ParameterlessLambda,
    ScopeIdx, SolvedTypeArgs, SparseMap,
};
use vlie_inference_constraints::Bound;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{Db, DeclOrigin, FileId, TypeId};
use vlie_type_model::{InferVarId, Nullability, Type, TypeKind};
use vlie_type_relations::functional::SamRule;

use crate::context::{
    CallableRefMeta, InferenceContext, Invocation, KotlinInvocationFact, LambdaReceiver,
    MemberKinds, ValidConversion,
};

/// A call's argument expressions and the types attributed to those expressions.
pub struct CallArguments<'a, 'db, T> {
    /// Argument expressions in written order.
    pub exprs: &'a [ExprId<'db>],
    /// Corresponding argument types in the same order.
    pub types: &'a [T],
}

/// Class type-argument substitution pair `(owner, args)`.
pub type ClsSubst<'db> = (TypeId<'db>, Vec<Type<'db>>);

/// The two stages of Kotlin capture inference. The first stage provides
/// assignment types and lexical environments. Only the completing stage
/// reads member assignment types and completed lexical ancestors.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InferenceStage {
    /// Provide grounded types to the inference dependency graph.
    Types,
    /// Walk with the types of capturing writes available.
    Complete,
    /// Member assignment revalidation with a supplied lexical environment.
    Validate,
}

/// The types a method has in place of its declared ones.
#[derive(Clone, Debug, Default)]
pub struct ChangedMethod<'db> {
    /// The new type at each declared parameter's position, the array for a
    /// variable-arity one; `None` keeps the declared type.
    pub parameters: Vec<Option<Type<'db>>>,
    /// Whether the last parameter is of variable arity; `None` keeps what the
    /// declaration says.
    pub variadic: Option<bool>,
    /// The new result type, `Unit` for `void`; `None` keeps the declared one.
    pub result: Option<Type<'db>>,
}

/// An overload that the change adds: a method under its new name, or with
/// parameters that its callers don't have yet.
#[derive(Clone, Debug)]
pub struct NewOverload<'db> {
    /// The declaration that gets the signature.
    pub member: MemberId<'db>,
    /// The name it is called by; `None` for a constructor.
    pub name: Option<SmolStr>,
    /// The name that it had, where each import and use of that one gets the
    /// new name.
    pub renamed_from: Option<SmolStr>,
    /// Its parameter types in order, the array for a variable-arity one.
    pub parameters: Vec<Type<'db>>,
    /// Whether the last parameter is of variable arity.
    pub variadic: bool,
    /// Whether another class than the declaring one can call it.
    pub inherited: bool,
    /// Whether the change also widens or narrows who can call it, so that
    /// the declared access says nothing.
    pub access_changes: bool,
}

/// The signatures that inference reads in place of the declared ones.
#[derive(Clone, Debug, Default)]
pub struct ChangedSignatures<'db> {
    /// What a caller of each method reads.
    pub methods: FxHashMap<MemberId<'db>, ChangedMethod<'db>>,
    /// What each method's own body reads.
    pub bodies: FxHashMap<FunctionLoc<'db>, ChangedMethod<'db>>,
    /// The overloads that callers may now mean.
    pub overloads: Vec<NewOverload<'db>>,
    /// The methods whose calls follow the change, so that no call of one
    /// counts as lost to an overload.
    pub followed: FxHashSet<MemberId<'db>>,
}

impl<'db> ChangedSignatures<'db> {
    /// `ty`, a type the refactoring gives a declaration, as a body of `ctx`
    /// reads it, `kotlin` saying that a Kotlin declaration writes it.
    fn read(ctx: &InferenceContext<'db>, ty: Type<'db>, kotlin: bool) -> Type<'db> {
        let read =
            vlie_type_views::platform_reading::canonicalize_type_in_view(ctx.db, ctx.view, ty);
        // Kotlin writes no type of unknown nullability.
        if kotlin && read.nullability(ctx.db) == Nullability::Unknown {
            read.with_top_nullability(ctx.db, Nullability::NotNull)
        } else {
            read
        }
    }

    /// The parameter types of the body `ctx` infers, `declared` where the
    /// change says nothing.
    pub fn body_parameter(
        ctx: &InferenceContext<'db>,
        position: usize,
        declared: Type<'db>,
    ) -> Type<'db> {
        let Some(changed) = Self::of_body(ctx) else {
            return declared;
        };
        match changed.parameters.get(position).copied().flatten() {
            Some(ty) => Self::read(ctx, ty, ctx.fim().language.is_kotlin()),
            None => declared,
        }
    }

    /// The new result type of the body `ctx` infers.
    pub fn body_result(ctx: &InferenceContext<'db>) -> Option<Type<'db>> {
        let result = Self::of_body(ctx)?.result?;
        Some(Self::read(ctx, result, ctx.fim().language.is_kotlin()))
    }

    fn of_body<'a>(ctx: &'a InferenceContext<'db>) -> Option<&'a ChangedMethod<'db>> {
        ctx.changed_signatures
            .as_ref()?
            .bodies
            .get(&ctx.func.declared(ctx.db))
    }

    /// What a caller reads of `member` in place of its declaration.
    pub fn of_method<'a>(
        ctx: &'a InferenceContext<'db>,
        member: MemberId<'db>,
    ) -> Option<&'a ChangedMethod<'db>> {
        ctx.changed_signatures.as_ref()?.methods.get(&member)
    }

    /// `ty`, a type the change gives `member`, as the calling body reads it.
    pub fn seen_by_caller(
        ctx: &InferenceContext<'db>,
        member: MemberId<'db>,
        ty: Type<'db>,
    ) -> Type<'db> {
        let kotlin = vlie_declaration_index::declaring_language(ctx.db, ctx.view, member.owner)
            .is_some_and(vlie_core::Language::is_kotlin);
        Self::read(ctx, ty, kotlin)
    }
}

/// The implicit parameter that `it` names somewhere.
#[derive(Copy, Clone)]
pub struct ImplicitIt<'db> {
    /// The lambda whose parameter it is.
    pub lambda: ParameterlessLambda<'db>,
    /// The parameter's type. `None` where the walk doesn't know the lambda's
    /// target, which may then give the lambda no parameter at all.
    pub ty: Option<Type<'db>>,
}

/// The three phases of §15.12.2, told apart by how a candidate is invoked.
/// Ordered: the first phase with an applicable candidate ends the search.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    /// §15.12.2.2: fixed-arity invocation, no boxing.
    Strict,
    /// §15.12.2.3: fixed-arity invocation, boxing allowed.
    Loose,
    /// §15.12.2.4: variable-arity invocation, the tail expanded.
    Variable,
}

/// Whether the diagnosis of a Java call found that no method applies to
/// it (JLS 15.12.2), which the call's typing reads.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Applicability {
    /// A method applies, or the call is diagnosed only after it is typed:
    /// its inference reports its own failure. A warning, such as J11008,
    /// or an ambiguity, J11006, leaves a method that applies, whose
    /// inference javac checks.
    Applies,
    /// No method applies. The diagnosis reported it, or an argument has an
    /// error of its own, as javac reports one error for the call: typing it
    /// infers the method it recovers through and reports no inference
    /// failure of it.
    NoneApplies,
}

/// One potentially applicable method of an invocation.
#[derive(Clone, Debug)]
pub struct Candidate<'db> {
    /// The method's identity and owner.
    pub name: ResolvedName<'db>,
    /// The method's simple name, `<init>` for a constructor.
    pub method_name: SmolStr,
    /// Its own type parameters; `None` when it declares none or is reached
    /// through a raw type, which erases them (JLS 4.8).
    pub type_params: Option<OwnTypeParams<'db>>,
    /// Its formal parameter types, the declaring class's type variables
    /// substituted with the receiver's arguments after capture of the
    /// receiver (JLS 15.12.2.1, 5.1.10), its own left as variables. A
    /// variable-arity method's last type is its array type, or a Kotlin
    /// `vararg`'s element type in a Kotlin call.
    /// At a Kotlin library call with omitted defaults, only the supplied
    /// arguments' formal types appear here, in argument order.
    pub params: Vec<Type<'db>>,
    /// The declared arity and defaults of a Kotlin candidate whose formals
    /// in `params` are already projected into the call's argument order.
    pub kotlin_mapping: Option<KotlinArgumentMapping<'db>>,
    /// Its result type, the declaring class's type variables substituted
    /// with the receiver's arguments projected upward, its own left as
    /// variables; `void` as [`TypeKind::Unit`], and the error type when the
    /// declaration doesn't say.
    pub result: CandidateResult<'db>,
    /// Whether it is variable-arity: `ACC_VARARGS` for a class file, `...`
    /// for source, `vararg` for Kotlin.
    pub varargs: bool,
    /// Java supplies the invocation descriptor at this call site (JLS 15.12.3).
    pub polymorphic_signature: bool,
    /// The indices of its own type parameters its `throws` clause names
    /// (JLS 18.1.3).
    pub throws: Vec<u16>,
    /// The types its `throws` clause names, substituted as its parameter
    /// types are.
    pub thrown: Vec<Type<'db>>,
    /// Whether the code under inference may use it by its declared access
    /// (JLS 6.6).
    pub accessible: bool,
    /// Whether it is abstract: declared so, or an interface method with no
    /// `default`, `static` or `private` body.
    pub is_abstract: bool,
    /// The declaring class and the type arguments its type variables took,
    /// when the site substituted them.
    pub cls_subst: Option<ClsSubst<'db>>,
    /// How the call's explicit type arguments fit its type parameters; one
    /// that doesn't fit makes it applicable in no phase (JLS 15.12.2.1); see
    /// `vlie_inference_functional::java_poly_arguments::with_explicit_type_args`.
    pub type_arg_fit: TypeArgFit,
    /// The implicit receiver that dispatches a member extension of a generic
    /// class, whose type arguments the candidate's types name.
    pub dispatch: Option<Type<'db>>,
    /// The type of the value the call passes as the receiver, when the call
    /// writes it nowhere, as an operator doesn't; an extension's receiver
    /// type is bounded by it.
    pub called_on: Option<Type<'db>>,
    /// The receiver type a Kotlin extension function declares, substituted as
    /// its parameter types are; `None` for a function that extends nothing.
    pub extended: Option<Type<'db>>,
}

impl<'db> Candidate<'db> {
    /// Whether the method declares type parameters of its own and isn't
    /// reached through a raw type.
    pub fn is_generic(&self) -> bool {
        self.type_params.is_some()
    }

    /// Whether the call's explicit type arguments fit the method, so that it
    /// can apply in some phase.
    pub fn type_args_fit(&self) -> bool {
        self.type_arg_fit == TypeArgFit::Fits
    }

    /// Whether the method comes from a library, with or without Kotlin metadata.
    pub fn declared_in_class_file(&self, ctx: &InferenceContext<'db>) -> bool {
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
    pub fn has_erased_generic_signature(&self, ctx: &InferenceContext<'db>) -> bool {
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
    pub fn own_type_params(&self) -> Option<(TypeId<'db>, usize)> {
        self.type_params
            .as_ref()
            .map(|own| (own.owner, own.names.len()))
    }

    /// The fixed-arity count of parameters the method requires.
    pub fn fixed_arity(&self) -> usize {
        if self.varargs {
            self.params.len().saturating_sub(1)
        } else {
            self.params.len()
        }
    }

    /// Whether a call of `arg_count` arguments can invoke the method by its
    /// arity (JLS 15.12.2.1): a variable-arity method takes any count from
    /// its fixed arity up.
    pub fn takes_arity(&self, arg_count: usize) -> bool {
        if self.varargs {
            arg_count >= self.fixed_arity()
        } else {
            arg_count == self.params.len()
        }
    }
}

/// What the diagnosis of a Java call concluded of its selection, which the
/// call's typing reads.
pub struct CallDiagnosis<'db> {
    /// The candidate the call invokes: `None` when none applies, or when
    /// several do and none is most specific.
    pub selected: Option<Candidate<'db>>,
    /// Whether the diagnosis found that no method applies.
    pub applicability: Applicability,
    /// The method the call selects by fixed arity, with the argument types
    /// the diagnosis read, whose last argument J11008 checks once the
    /// invocation is typed (`CallDiagnosisOps::check_typed`).
    pub fixed_arity_varargs: Option<(Candidate<'db>, Vec<Type<'db>>)>,
}

/// One overload selection at a call site (JLS 15.12.2): the candidates, the
/// ones selection chose among, which arguments are pertinent, the first
/// phase with an applicable candidate and the most specific of those. The
/// call's typing and its diagnosis both read it, so the selection runs once
/// per call site: a bare call's and a constructor call's in place, and a
/// Java call through a receiver's over the methods of the name its type has,
/// a local or anonymous class's read from its body ([`ReceiverSelection`]).
/// A call no method applies to is typed through a recovery candidate
/// taken from the same selection. A diamond creation's is made among
/// its constructors read as generic methods ([`DiamondSelection`]),
/// which its inference and its diagnosis read.
pub struct CallSelection<'db> {
    /// Every candidate, as the call's explicit type arguments make it.
    pub lists: Vec<Candidate<'db>>,
    /// The accessible candidates, when only some are accessible and one of
    /// them applies; selection then chose among these alone.
    pub accessible: Option<Vec<Candidate<'db>>>,
    /// The call's explicit type arguments the candidates were read with.
    pub type_args: Vec<Type<'db>>,
    /// Each argument's type as selection reads it (15.12.2.2).
    pub pertinent: Vec<Type<'db>>,
    /// The first phase in which a candidate of the pool applies, and the
    /// indices into the pool of those that apply in it.
    pub applicable: Option<(Phase, Vec<usize>)>,
    /// The index into the pool of the most specific applicable candidate.
    pub best: Option<usize>,
    /// Whether JLS 15.12.2.5 identified a unique most specific applicable
    /// candidate in the winning phase.
    pub has_unique_best: bool,
    /// Whether an argument whose type didn't resolve leaves open which of
    /// several candidates with different results the call invokes.
    pub undecided: bool,
}

/// The selection a Java call through a receiver made among `candidates`,
/// the methods of its name the receiver's class type `site` has, its own and
/// inherited ones together (JLS 15.12.2.1): the call's typing makes it once
/// and types the method it selects, and the call's diagnosis through the
/// same `site` reads it rather than select again.
pub struct ReceiverSelection<'db> {
    pub site: Type<'db>,
    pub selection: CallSelection<'db>,
    /// The applicability diagnosis, established before invocation inference
    /// and retained for the checks that need the invocation's final type.
    pub diagnosis: CallDiagnosis<'db>,
}

/// The one overload selection of a diamond creation of the generic class
/// `tid` (JLS 15.9.3) among its constructors read as generic methods over
/// the class's type parameters (`diamond_constructor_candidates`), for
/// arguments of the types `arg_types`: the diamond's typing makes it and
/// solves the constructor it selects, and the creation's diagnosis reads the
/// one the typing made last (`made_diamond_selection`).
pub struct DiamondSelection<'db> {
    pub tid: TypeId<'db>,
    pub arg_types: Vec<Type<'db>>,
    pub cls_count: usize,
    pub selection: CallSelection<'db>,
}

/// What a change makes of the methods that a method reference can mean.
pub struct ReferencedAfter<'a, 'db> {
    /// The overloads that it can mean too, in place of the methods that the
    /// change rewrites.
    pub overloads: Vec<&'a NewOverload<'db>>,
    /// The new name of the method that it means.
    pub renamed: Option<&'a str>,
}

/// The lookup of one method reference (JLS 15.13.1), computed once where the
/// reference is attributed and read by every rule about it (ADR-0705):
/// whether it is exact, the members it may denote, its compile-time
/// declaration for a function type, and an exact reference's own parameter
/// and result types. It holds only what no function type changes; the
/// declaration for a function type is searched from it on demand, so nothing
/// one candidate's target decides is kept for another.
/// What JLS 15.12.2.1's and 15.13.1's arity rules read of a member a
/// reference may denote, from its one candidate as declared, whichever
/// origin declares it.
#[derive(Copy, Clone, Debug)]
pub struct MemberArity<'db> {
    /// The member's class and index.
    pub member: (TypeId<'db>, u32),
    /// How many parameters it declares.
    pub arity: usize,
    /// Whether it is variable arity.
    pub varargs: bool,
    /// Whether it is static; a constructor counts as either.
    pub is_static: Option<bool>,
    /// Whether the code the reference is written in may use it (JLS 6.6).
    pub accessible: bool,
}

/// The parameters an exact method reference's one method declares, when
/// each is a type no target changes, and the class the first parameter of
/// an unbound reference must reach.
#[derive(Clone, Debug)]
pub struct ExactMethodRef<'db> {
    /// The method's parameter types, in order.
    pub params: Box<[Type<'db>]>,
    /// For a reference `Type::instanceMethod`, the class whose instance the
    /// function type's first parameter supplies; `None` for a static method
    /// or a bound receiver.
    pub receiver: Option<Type<'db>>,
}

/// An exact reference's one method, read as a member of the type searched,
/// the receiver's type arguments substituted (JLS 15.13.1, 4.5.2).
#[derive(Clone, Debug)]
pub struct ExactMethod<'db> {
    /// Its parameter types and receiver, when each parameter is a type no
    /// function type changes.
    pub params: Option<ExactMethodRef<'db>>,
    /// Its result, when that is a type no function type changes.
    pub result: Option<Type<'db>>,
}

#[derive(Clone, Debug)]
pub struct ReferenceSite<'db> {
    /// The class searched for a single qualifier or the first contributing bound.
    pub tid: TypeId<'db>,
    /// Whether an expression supplies the receiver.
    pub bound: bool,
    /// The method's name, `new` for a constructor reference.
    pub name: smol_str::SmolStr,
    /// The qualifier as written, including the symbolic receiver of T::m.
    pub self_ty: Type<'db>,
    /// The applied type or intersection searched for members.
    pub qualifier: Type<'db>,
    /// The members the reference may denote, see `method_ref_candidates`.
    pub candidates: Vec<vlie_name_resolution::ResolvedName<'db>>,
    /// What the arity rules read of each of `candidates` whose declaration
    /// can be read, in their order.
    pub arities: Vec<MemberArity<'db>>,
    /// Whether any of `arities` is accessible, in which case
    /// inaccessible candidates are excluded from the arity rules.
    pub any_accessible: bool,
    /// The one method of an exact reference; `None` for an inexact one.
    pub exact: Option<ExactMethod<'db>>,
}

/// The compile-time declaration a method reference has for one function type
/// (JLS 15.13.1).
#[derive(Copy, Clone, Debug)]
pub enum Declaration<'db> {
    /// The method the reference denotes.
    Found(TypeId<'db>, u32),
    /// No method of the name applies to the function type's parameters.
    Missing,
    /// An unbound reference's first search finds a method and its second
    /// finds one too, and neither of JLS 15.13.1's rules picks one: javac's
    /// `invalid.mref` with `ref.ambiguous`.
    Ambiguous,
}

impl<'db> Declaration<'db> {
    /// The method found, `None` when there is none or the searches disagree.
    pub fn found(self) -> Option<(TypeId<'db>, u32)> {
        match self {
            Declaration::Found(owner, index) => Some((owner, index)),
            Declaration::Missing | Declaration::Ambiguous => None,
        }
    }
}

/// The method a method reference denotes (JLS 15.13.1), as the function
/// type's parameters invoke it: its parameters, aligned with those past an
/// unbound reference's receiver, and its return type, both in the method's
/// own type parameters, owned by `owner`, with its class's type parameters
/// taken from the type it is a member of. Instantiated apart
/// (`ReferencedMethodOps::instantiate`) or, for an inexact reference
/// to a generic method in argument position, joined to the enclosing
/// invocation's solve (ADR-0652, JLS 18.2.1).
#[derive(Clone, Debug)]
pub struct ReferencedMethod<'db> {
    /// The owner of the method's type-parameter placeholders.
    pub owner: TypeId<'db>,
    /// Each of the method's own type parameters' declared bounds; empty for
    /// a method that isn't generic.
    pub declared_bounds: Vec<Vec<Type<'db>>>,
    /// The parameter types the function type's parameters meet, past the
    /// receiver of an unbound reference.
    pub params: Vec<Type<'db>>,
    /// The declared return type.
    pub ret: Type<'db>,
    /// The receiver an unbound reference's function type takes first.
    pub receiver: Option<Type<'db>>,
}

/// The mapped, arity-compatible candidates that a Kotlin call can invoke,
/// shared between `resolve_call_signature` and
/// `positions_candidates_disagree_on`.
pub enum CallCandidates<'db> {
    /// A single-argument Kotlin SAM constructor (`Check { ... }`), which has
    /// one synthetic function target and no competing overloads.
    SamConstructor(Type<'db>),
    /// Mapped extension candidates for a receiver call carrying a callback.
    Extensions(Vec<Candidate<'db>>),
    /// Mapped method, constructor, or scope-resolved function candidates.
    Functions(Vec<Candidate<'db>>),
    /// Mapped members the body can't access. The call takes none of them, so
    /// they say what its arguments are only where nothing else takes it.
    Inaccessible(Vec<Candidate<'db>>),
}

/// A Java or Kotlin generic invocation (or Java diamond creation) in argument
/// or lambda-result position whose target is not yet a proper type, kept so
/// that the enclosing invocation can solve it jointly (JLS 18.5.2, K2
/// `Partial` and postponed-atom completion): the enclosing call adds the
/// nested call's inference variables and bounds to its own inference context
/// and meets the nested return type with the enclosing parameter, rather than
/// solving the nested call alone first.
///
/// Every type keeps the callee's placeholders, owned by `owner`, as a
/// `Problem`'s do.
#[derive(Clone, Debug)]
pub struct NestedCall<'db> {
    /// The nested invocation or diamond creation.
    pub call: vlie_hir_queries::ExprId<'db>,
    /// The owner of the nested callee's type-parameter placeholders.
    pub owner: TypeId<'db>,
    /// Each type parameter's declared bounds (JLS 18.1.3).
    pub declared_bounds: Vec<Vec<Type<'db>>>,
    /// `(parameter, argument)` pairs of the nested call's own arguments.
    pub pairs: Vec<(Type<'db>, Type<'db>)>,
    /// The nested call's own arguments that are nested calls in turn.
    pub joined: Vec<Joined<'db>>,
    /// The declared return type, which meets the enclosing parameter.
    pub ret: Type<'db>,
    /// The type parameters the callee's `throws` clause names.
    pub throws: Vec<u16>,
    /// The variables the enclosing check phase resolved before it
    /// attributed one of `pending`, each with its instantiation (JLS
    /// 18.5.2.2).
    pub exact: Vec<(u16, Type<'db>)>,
    /// Bounds gathered from attributed Kotlin builder lambdas.
    pub recorded: Vec<(InferVarId, Bound<'db>)>,
    /// The nested call's implicitly typed lambdas and inexact method
    /// references not attributed yet, each with its pair in `pairs`: their
    /// input variables are resolved in the enclosing invocation's context,
    /// which attributes them (JLS 18.5.2.2).
    pub pending: Vec<(usize, vlie_hir_queries::ExprId<'db>)>,
}

/// One argument of an invocation that joins its inference: the index of its
/// pair in the invocation's pairs, and what it joins.
#[derive(Clone, Debug)]
pub struct Joined<'db> {
    pub pair: usize,
    pub kind: JoinedKind<'db>,
}

/// What a joined argument brings to the enclosing invocation's bound set.
#[derive(Clone, Debug)]
pub enum JoinedKind<'db> {
    /// A generic method call or a diamond: its problem, whose return type
    /// meets the parameter.
    Call(Box<NestedCall<'db>>),
    /// A Kotlin branching argument (`if`, `when`, `try`, `?:`, block) whose
    /// leaf values each meet the enclosing parameter (with the Elvis LHS
    /// meeting the nullable form of the parameter).
    Branches(Vec<BranchResult<'db>>),
    /// A lambda whose body is attributed: an explicitly typed one, or an
    /// implicitly typed one the check phase attributed once its input
    /// variables were resolved (JLS 18.5.2.2).
    Lambda(JoinedLambda<'db>),
    /// An inexact method reference whose compatibility constraints wait
    /// until the function type's inputs are instantiated (JLS 18.5.2.2).
    MethodRef(JoinedReference<'db>),
}

/// One leaf branch value of a joined Kotlin branching argument.
#[derive(Clone, Debug)]
pub struct BranchResult<'db> {
    /// The branch's nested generic call or concrete type.
    pub value: LambdaResult<'db>,
    /// Whether this leaf sits on the nullable left-hand side of an Elvis
    /// (`?:`) operator, so it constrains the nullable form of the parameter.
    pub nullable_target: bool,
}

/// A reference supplies either the method's own inference problem or an
/// already attributed signature (JLS 18.2.1).
#[derive(Clone, Debug)]
pub enum JoinedReference<'db> {
    /// The referenced method's type variables join the enclosing call.
    Generic(ReferencedMethod<'db>),
    /// The signature selected against the resolved target inputs, with an
    /// unbound instance reference's receiver included in its parameters.
    Signature {
        params: Box<[Type<'db>]>,
        ret: Type<'db>,
    },
}

/// What an attributed lambda brings to an invocation's bound set:
/// `‹lambda → T›` reduces to `‹Fi = Gi›` for each declared parameter type
/// `Fi` of an explicitly typed lambda and the function type's parameter
/// `Gi`, and to `‹e → R›` for each result expression `e` and the function
/// type's result `R`, each on its own, with no common type formed across
/// them (JLS 18.2.1, 15.27.3). A body with no result expression adds no
/// result constraint, whether it is void-compatible or can't complete
/// normally. A generic call or diamond among the results propagates its
/// inference context into the invocation's, as javac's `Infer` does
/// (`shouldPropagate`).
#[derive(Clone, Debug)]
pub struct JoinedLambda<'db> {
    /// The declared parameter types of an explicitly typed lambda; `None`
    /// for an implicitly typed one, whose parameters are the function
    /// type's own and bound nothing.
    pub params: Option<Vec<Type<'db>>>,
    /// One entry per result expression.
    pub results: Vec<LambdaResult<'db>>,
}

/// One result expression of a joined lambda.
#[derive(Clone, Debug)]
pub enum LambdaResult<'db> {
    /// A generic call or diamond that kept its problem.
    Call(Box<NestedCall<'db>>),
    /// A Kotlin branching expression (`if`/`when`/`try`/`?:`) containing nested
    /// generic calls at its leaves.
    Branches(Box<[BranchResult<'db>]>),
    /// Any other result, by its type.
    Type(Type<'db>),
}

const _: () = assert!(std::mem::size_of::<LambdaResult<'_>>() <= 32);
const _: () = assert!(std::mem::size_of::<JoinedKind<'_>>() <= 96);

/// The receiver of a call through an expression or a type, as the class
/// whose member is looked up sees it.
#[derive(Copy, Clone, Debug)]
pub struct Receiver<'db> {
    /// The receiver's type, whose arguments the member's declaring class
    /// takes, through the supertype chain when that class is an ancestor.
    pub ty: Type<'db>,
    /// The receiver's type where the member search started, which a
    /// self-typed result (`SELF` of `X<SELF extends X<SELF>>` reached through
    /// `X<?>`) names.
    pub whole: Type<'db>,
    /// The receiver's type as the call writes it, which decides whether the
    /// member is reached through a raw type (JLS 4.8); `None` when unknown.
    pub written: Option<Type<'db>>,
}

impl<'db> Receiver<'db> {
    /// A receiver whose type is the one the call writes.
    pub fn written(ty: Type<'db>) -> Self {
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
pub enum Site<'db> {
    /// As declared, the class's type variables left as they are.
    Declared,
    /// An unqualified call, through the enclosing class's view of the
    /// declaring class (JLS 15.12.1).
    ImplicitSelf,
    /// A call through a receiver.
    Receiver(Receiver<'db>),
}

/// A method's own type parameters, as a candidate holds them.
#[derive(Clone, Debug)]
pub struct OwnTypeParams<'db> {
    /// The owner of the type variables, keyed by the method's location
    /// (`vlie_declaration_index::method_type_param_owner`).
    pub owner: TypeId<'db>,
    /// Each type parameter's name.
    pub names: Box<[SmolStr]>,
    /// Each type parameter's declared bounds, substituted as the candidate's
    /// parameter types are, the method's own variables intact so an
    /// F-bounded parameter bounds itself.
    pub bounds: Vec<Vec<Type<'db>>>,
    /// When `owner` is a synthetic combined owner (a JLS 15.9.3 diamond
    /// constructor combining the class's and constructor's type parameters),
    /// the real rigid `TypeKind::TypeParam` for each index so JLS 18.5.4
    /// `more_specific` reads its declared bounds without colliding with the
    /// other candidate's inference owner.
    pub rigid_params: Option<Box<[Type<'db>]>>,
}

/// A candidate's result carries its origin through substitutions. Probing
/// it to type arguments or compare overloads must not add an edge to the
/// implicit-return graph. Only consuming the chosen result does that.
#[derive(Copy, Clone, Debug)]
pub struct CandidateResult<'db> {
    pub ty: Type<'db>,
    /// The function whose implicit return type `ty` is, if it is one.
    pub implicit_return: Option<FunctionLoc<'db>>,
}

impl<'db> CandidateResult<'db> {
    /// A result its declaration states, or one a synthetic member has.
    pub fn declared(ty: Type<'db>) -> Self {
        Self {
            ty,
            implicit_return: None,
        }
    }

    /// The result of the body `callee` of `file`, which declares no type.
    pub fn inferred(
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
    pub fn probe(self) -> Type<'db> {
        self.ty
    }

    /// The result type, recorded as used by the body under inference.
    pub fn read(self, ctx: &InferenceContext<'db>) -> Type<'db> {
        if let Some(callee) = self.implicit_return {
            ctx.record_implicit_return(callee);
        }
        self.ty
    }

    /// The result with its type mapped by `f`, as substituting the
    /// candidate's type variables does: still the same function's result.
    pub fn map(self, f: impl FnOnce(Type<'db>) -> Type<'db>) -> Self {
        Self {
            ty: f(self.ty),
            implicit_return: self.implicit_return,
        }
    }
}

/// How a call's explicit type arguments fit the candidate's type parameters.
/// Java checks their count and bounds in `Infer.rawInstantiate`; Kotlin
/// requires the declared count in `MapTypeArguments`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TypeArgFit {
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
pub struct KotlinArgumentMapping<'db> {
    /// The number of defaulted parameters the call leaves unbound.
    pub omitted_defaults: usize,
    /// Whether the original declaration has a vararg parameter.
    pub varargs: bool,
    /// Substituted element type of the declaration's vararg parameter, when
    /// `varargs` is `true`.
    pub vararg_element: Option<Type<'db>>,
    /// Formals in declaration order before projection, retained only when an
    /// opt-in lowering consumer needs the actual selected signature.
    pub declaration_params: Option<Box<[Type<'db>]>>,
}

/// The property a Java getter gives a receiver. It keeps the getter the
/// lookup selected, which every use of the property reads.
#[derive(Clone, Debug)]
pub struct JavaProperty<'db> {
    /// The class type the accessors are members of: the receiver's own, or
    /// its Java class for a mapped type that shows the getter.
    pub receiver: Type<'db>,
    /// The property name used to reach the selected getter.
    pub name: SmolStr,
    /// Whether a record or annotation declares this property by its own name.
    pub direct: bool,
    /// The selected getter.
    pub getter: JavaPropertyAccessor<'db>,
}

/// A Java getter accessor stored inside [`JavaProperty`].
#[derive(Clone, Debug)]
pub struct JavaPropertyAccessor<'db> {
    /// The class that declares it, and its index there.
    pub member: (TypeId<'db>, u32),
    /// The method with the receiver's type arguments in its types.
    pub candidate: Candidate<'db>,
    /// The enclosing type of the class that declares it, whose arguments its
    /// result can name.
    pub outer: Option<Type<'db>>,
}

/// Combined output of a single opted-in inference pass that retains both the
/// standard [`InferenceResult`] and the opt-in [`BodyLoweringFacts`].
#[derive(Clone, PartialEq)]
pub struct BodyInferenceWithFacts<'db> {
    /// Grounded per-body type inference result.
    pub result: Arc<InferenceResult<'db>>,
    /// Grounded per-body lowering facts collected in the same inference pass.
    pub facts: Arc<BodyLoweringFacts<'db>>,
}

/// Grounded invocation and varargs shape recorded for a call expression.
#[derive(Clone, PartialEq, Eq)]
pub struct LoweringInvocation<'db> {
    /// The selected method or constructor definition, or the class itself
    /// for an implicit default constructor without a member index.
    pub member: DefId<'db>,
    /// Whether the invocation uses JLS 15.12.3 signature polymorphism.
    pub polymorphic_signature: bool,
    /// Element type of the varargs array created by a variable-arity call, or
    /// `None` for fixed-arity calls.
    pub vararg_element: Option<Type<'db>>,
    /// Arguments that converted only by unchecked conversion, sorted by
    /// expression ID, paired with the formal parameter type they met.
    pub unchecked_args: Box<[(ExprId<'db>, Type<'db>)]>,
    /// Whether an inferred or explicit type argument met its declared bound
    /// only by unchecked conversion.
    pub unchecked_bound: bool,
    /// Return type imposed by an enclosing cast on a signature-polymorphic
    /// invocation, when present.
    pub polymorphic_cast_target: Option<Type<'db>>,
    /// Selected formal parameter types in declaration order, where retained.
    pub signature_parameters: Option<Box<[Type<'db>]>>,
    /// Selected Java return type, when recorded by overload selection.
    pub signature_result: Option<Type<'db>>,
    /// Substituted declared extension receiver, for a Kotlin extension.
    pub extension_receiver: Option<Type<'db>>,
    /// Whether the selected callable is a suspend function.
    pub suspend: bool,
}

/// Grounded method- or callable-reference site metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoweringReferenceSite<'db> {
    /// Receiver or qualifier type searched for the referenced member, or
    /// `None` for unqualified Kotlin top-level references (`::helper`).
    pub qualifier_type: Option<Type<'db>>,
    /// Whether an expression supplies the receiver instance (`x::m` vs `T::m`).
    pub bound: bool,
    /// Referenced member name (`"new"` for Java constructor references).
    pub name: SmolStr,
    /// Whether a Java unbound method reference searched a raw type.
    pub raw_qualifier: bool,
    /// Whether a Kotlin callable reference used adaptation (defaults, varargs,
    /// `Unit` coercion, or `suspend` conversion).
    pub kotlin_adapted: bool,
    /// For Kotlin property references, `Some(true)` for `var` and `Some(false)`
    /// for `val`; `None` for function or constructor references.
    pub kotlin_property_mutable: Option<bool>,
}

/// Solved implicit receiver of a Kotlin function literal together with the
/// literal expression and effective `this@label` name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoweringLambdaReceiver<'db> {
    /// The function literal expression.
    pub lambda: ExprId<'db>,
    /// The grounded receiver type.
    pub ty: Type<'db>,
    /// Effective label (`label@`, local function name, or enclosing call name).
    pub label: Option<SmolStr>,
}

/// One closure or inner-class write to a captured mutable local variable.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CapturedWrite<'db> {
    /// Body performing the write.
    pub body: FunctionLoc<'db>,
    /// Assignment or update expression performing the write.
    pub expr: ExprId<'db>,
    /// Grounded value type written, when resolved.
    pub value_type: Option<Type<'db>>,
}

/// A local variable mutated from a capturing closure or inner class.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapturedMutableLocal<'db> {
    /// Captured mutable local binding in the declaring body.
    pub binding: BindingId<'db>,
    /// Writes targeting `binding`, sorted deterministically by body and
    /// expression ID.
    pub writes: Box<[CapturedWrite<'db>]>,
}

/// Kind of implicit coercion or conversion applied by inference at an
/// expression site.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CoercionKind {
    /// Java primitive widening conversion (JLS 5.1.2).
    PrimitiveWidening,
    /// Java constant narrowing conversion (JLS 5.2) or Kotlin untyped integer
    /// constant contextual adaptation.
    PrimitiveNarrowing,
    /// Java primitive boxing conversion (JLS 5.1.7) or Kotlin non-null
    /// primitive to nullable/reference boxing.
    Boxing,
    /// Java primitive unboxing conversion (JLS 5.1.8) or Kotlin nullable or
    /// platform wrapper to non-null primitive unboxing.
    Unboxing,
    /// Java or Kotlin lambda or method/callable reference conversion to a
    /// functional (SAM) interface.
    SamConversion,
    /// Java unchecked conversion from a raw type to a parameterized type or
    /// erased unchecked invocation result (JLS 5.1.9).
    UncheckedErasure,
    /// Kotlin smart-cast narrowing check from a declared type to a narrowed
    /// subtype.
    SmartCast,
    /// Kotlin platform-type (`T!`) to non-null (`T`) nullability check.
    NullCheck,
    /// Kotlin plain function or callable reference adapted to a `suspend`
    /// function target.
    SuspendConversion,
    /// Kotlin lambda tail expression whose non-`Unit` value is discarded for a
    /// `Unit` target.
    UnitCoercion,
}

/// One grounded coercion applied to an expression.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Coercion<'db> {
    /// Conversion kind.
    pub kind: CoercionKind,
    /// Grounded source type before coercion.
    pub from: Type<'db>,
    /// Grounded target type after coercion.
    pub to: Type<'db>,
}

/// Opt-in per-body lowering facts retained in the same pass as type inference.
///
/// Every stored type is grounded (contains no inference variables or
/// invocation-local captures), and every table has deterministic ordering so
/// structural equality backdates cleanly in Salsa.
#[derive(Clone, PartialEq)]
pub struct BodyLoweringFacts<'db> {
    /// Selected invocation and varargs shapes per call expression.
    pub invocations: SparseMap<ExprId<'db>, LoweringInvocation<'db>>,
    /// Grounded signatures of intrinsic operations or contextual functional
    /// descriptors without a declaration selection.
    pub intrinsic_signatures: SparseMap<ExprId<'db>, Type<'db>>,
    /// Types of ignored Kotlin destructuring positions, keyed by their
    /// synthetic receiver reads. They are declarations, not invocations.
    pub ignored_component_types: SparseMap<ExprId<'db>, Type<'db>>,
    /// Solved type arguments per generic call expression.
    pub method_type_args: SparseMap<ExprId<'db>, SolvedTypeArgs<'db>>,
    /// Assignment conversion target type per expression.
    pub assignment_targets: SparseMap<ExprId<'db>, Type<'db>>,
    /// Contextual argument targets, before deciding whether conversion is needed.
    pub argument_targets: Box<[(ExprId<'db>, Type<'db>)]>,
    /// Functional (SAM) interface target type per lambda or method reference.
    pub functional_targets: SparseMap<ExprId<'db>, Type<'db>>,
    /// Expected result type per lambda expression.
    pub lambda_targets: SparseMap<ExprId<'db>, Type<'db>>,
    /// Method- and callable-reference site metadata per reference expression.
    pub reference_sites: SparseMap<ExprId<'db>, LoweringReferenceSite<'db>>,
    /// Implicit lambda receiver scopes keyed by the lambda body scope.
    pub lambda_receiver_scopes: SparseMap<ScopeIdx<'db>, LoweringLambdaReceiver<'db>>,
    /// Mutable locals captured and mutated by closures or inner classes.
    pub captured_mutable_locals: Box<[CapturedMutableLocal<'db>]>,
    /// Implicit coercions applied during inference, sorted by expression ID
    /// and [`CoercionKind`].
    pub coercions: Box<[(ExprId<'db>, Coercion<'db>)]>,
}

impl<'db> BodyLoweringFacts<'db> {
    /// Returns empty lowering facts with no heap allocations.
    pub fn empty() -> Self {
        Self {
            invocations: SparseMap::empty(),
            intrinsic_signatures: SparseMap::empty(),
            ignored_component_types: SparseMap::empty(),
            method_type_args: SparseMap::empty(),
            assignment_targets: SparseMap::empty(),
            argument_targets: Box::new([]),
            functional_targets: SparseMap::empty(),
            lambda_targets: SparseMap::empty(),
            reference_sites: SparseMap::empty(),
            lambda_receiver_scopes: SparseMap::empty(),
            captured_mutable_locals: Box::new([]),
            coercions: Box::new([]),
        }
    }

    /// Returns the recorded invocation shape for `expr`, if any.
    #[inline]
    pub fn invocation(&self, expr: ExprId<'db>) -> Option<&LoweringInvocation<'db>> {
        self.invocations.get(expr)
    }

    /// Returns the solved generic type arguments for `expr`, if any.
    #[inline]
    pub fn method_type_args(&self, expr: ExprId<'db>) -> Option<&SolvedTypeArgs<'db>> {
        self.method_type_args.get(expr)
    }

    /// Returns the recorded assignment conversion target type for `expr`, if
    /// any.
    #[inline]
    pub fn assignment_target(&self, expr: ExprId<'db>) -> Option<Type<'db>> {
        self.assignment_targets.get(expr).copied()
    }

    /// Returns the functional (SAM) interface target type for `expr`, if any.
    #[inline]
    pub fn functional_target(&self, expr: ExprId<'db>) -> Option<Type<'db>> {
        self.functional_targets.get(expr).copied()
    }

    /// Returns the expected result type for lambda `expr`, if any.
    #[inline]
    pub fn lambda_target(&self, expr: ExprId<'db>) -> Option<Type<'db>> {
        self.lambda_targets.get(expr).copied()
    }

    /// Returns the method- or callable-reference site metadata for `expr`, if
    /// any.
    #[inline]
    pub fn reference_site(&self, expr: ExprId<'db>) -> Option<&LoweringReferenceSite<'db>> {
        self.reference_sites.get(expr)
    }

    /// Returns the implicit receiver entry for lambda body `scope`, if any.
    #[inline]
    pub fn lambda_receiver_scope(
        &self,
        scope: ScopeIdx<'db>,
    ) -> Option<&LoweringLambdaReceiver<'db>> {
        self.lambda_receiver_scopes.get(scope)
    }

    /// Returns all captured mutable locals in ascending binding order.
    #[inline]
    pub fn captured_mutable_locals(&self) -> &[CapturedMutableLocal<'db>] {
        &self.captured_mutable_locals
    }

    /// Returns all coercions recorded at `expr`, in [`CoercionKind`] order.
    pub fn coercions_of(&self, expr: ExprId<'db>) -> impl Iterator<Item = Coercion<'db>> + '_ {
        let key = expr.into_raw().into_u32();
        let start = self
            .coercions
            .partition_point(|(id, _)| id.into_raw().into_u32() < key);
        self.coercions[start..]
            .iter()
            .take_while(move |(id, _)| *id == expr)
            .map(|(_, coercion)| *coercion)
    }

    /// Returns all coercions in the body, sorted by expression ID and kind.
    #[inline]
    pub fn coercions(&self) -> &[(ExprId<'db>, Coercion<'db>)] {
        &self.coercions
    }
}

/// Owned inputs transferred from `InferenceContext::fixup_with_lowering_facts`
/// into `extract_lowering_facts`.
pub struct LoweringFactsInput<'a, 'db> {
    pub db: &'db dyn Db,
    pub file: FileId,
    pub view: vlie_declaration_index::ClassViewKey<'db>,
    /// The conversion rule of the body's language and compiler.
    pub sam_rule: SamRule,
    pub body: &'a vlie_hir_queries::Body<'db>,
    pub expr_types: &'a [Option<Type<'db>>],
    pub solved_postponed: &'a FxHashMap<InferVarId, Type<'db>>,
    pub members: &'a mut MemberKinds<'db>,
    pub method_type_args: &'a SparseMap<ExprId<'db>, SolvedTypeArgs<'db>>,
    pub java_invocations: FxHashMap<ExprId<'db>, Invocation<'db>>,
    pub kotlin_invocations: FxHashMap<ExprId<'db>, KotlinInvocationFact<'db>>,
    pub intrinsic_signatures: FxHashMap<ExprId<'db>, Type<'db>>,
    pub polymorphic_cast_targets: &'a FxHashMap<ExprId<'db>, Type<'db>>,
    pub assignment_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    pub functional_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    pub lambda_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    pub reference_sites: FxHashMap<ExprId<'db>, ReferenceSite<'db>>,
    pub raw_method_ref_qualifiers: &'a FxHashMap<ExprId<'db>, bool>,
    pub kotlin_callable_refs: FxHashMap<ExprId<'db>, CallableRefMeta>,
    pub kotlin_reference_sites: FxHashMap<ExprId<'db>, (Option<Type<'db>>, bool, SmolStr)>,
    pub lambda_receiver_scopes: &'a FxHashMap<ScopeIdx<'db>, LambdaReceiver<'db>>,
    pub implicit_lambda_labels: &'a FxHashMap<ExprId<'db>, SmolStr>,
    pub captured_mutable_locals: Box<[CapturedMutableLocal<'db>]>,
    pub valid_conversions: FxHashMap<ExprId<'db>, ValidConversion<'db>>,
    pub call_arg_targets: FxHashMap<ExprId<'db>, Vec<(ExprId<'db>, Type<'db>)>>,
    pub operator_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    pub sam_conversions: FxHashMap<ExprId<'db>, (Type<'db>, Type<'db>)>,
    pub smart_casts: &'a FxHashSet<ExprId<'db>>,
    pub smart_cast_declared_types: FxHashMap<ExprId<'db>, (Type<'db>, Type<'db>)>,
    pub contextual_integer_types: &'a FxHashMap<ExprId<'db>, Type<'db>>,
    pub discarded_lambda_values: &'a [ExprId<'db>],
}

/// Whether `ty` is or contains a genuine unresolved error type rather than a
/// modeled Kotlin builtin class in a compilation without the standard library.
pub fn is_coercion_error<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    if !ty.has_error(db) {
        return false;
    }
    let mut stack = vec![ty];
    let mut seen = FxHashSet::default();
    while let Some(cur) = stack.pop() {
        if !cur.has_error(db) || !seen.insert(cur) {
            continue;
        }
        match cur.kind(db) {
            TypeKind::Error => return true,
            TypeKind::Applied { base, args, outer } => {
                if matches!(base.origin_ref(db), vlie_salsa::DeclOrigin::Error)
                    && !vlie_declaration_index::is_kotlin_builtin(base.fqn_ref(db))
                {
                    return true;
                }
                if let Some(o) = outer {
                    stack.push(*o);
                }
                for arg in args.iter() {
                    if let Some(t) = arg.inner() {
                        stack.push(t);
                    }
                }
            }
            TypeKind::Array(elem) => stack.push(*elem),
            TypeKind::Flexible { lower, upper } => {
                stack.push(*lower);
                stack.push(*upper);
            }
            TypeKind::Intersection(parts) => stack.extend(parts.iter().copied()),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(r) = receiver {
                    stack.push(*r);
                }
                stack.extend(params.iter().copied());
                stack.push(*ret);
            }
            captured @ TypeKind::Captured { .. } => {
                stack.extend(captured.capture_bounds());
            }
            _ => return true,
        }
    }
    false
}
