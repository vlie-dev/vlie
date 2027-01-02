// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The candidates of an invocation and what overload selection makes of them.

use smol_str::SmolStr;
use vlie_hir_queries::FunctionLoc;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, SourceFile, TypeId};
use vlie_type_model::Type;

use super::ClsSubst;
use crate::context::InferenceContext;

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
    /// variables; `void` as [`vlie_type_model::TypeKind::Unit`], and the error
    /// type when the declaration doesn't say.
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

    /// The class-file member the candidate is, as (owner, member index).
    fn class_file_member(&self, ctx: &InferenceContext<'db>) -> Option<(TypeId<'db>, u32)> {
        match &self.name {
            ResolvedName::Member {
                owner,
                member_index,
            }
            | ResolvedName::Extension {
                receiver: owner,
                member_index,
            } if matches!(owner.origin_ref(ctx.db), DeclOrigin::Bytecode) => {
                Some((*owner, *member_index))
            }
            _ => None,
        }
    }

    /// Whether the method comes from a library, with or without Kotlin metadata.
    pub fn declared_in_class_file(&self, ctx: &InferenceContext<'db>) -> bool {
        self.class_file_member(ctx).is_some()
    }

    /// Whether a class-file signature lacks its Kotlin declaration types.
    /// A JVM signature alone can erase information Kotlin inference needs.
    pub fn has_erased_generic_signature(&self, ctx: &InferenceContext<'db>) -> bool {
        self.class_file_member(ctx).is_some_and(|(owner, index)| {
            let decl = ctx.type_decl(owner);
            decl.kotlin_type_parameters(index).is_none()
                || decl.kotlin_value_parameters(index).is_none()
                || decl.kotlin_return_type(index).is_none()
        })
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
        file: SourceFile,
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
