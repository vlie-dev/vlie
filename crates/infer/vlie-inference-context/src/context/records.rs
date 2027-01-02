// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The records an [`InferenceContext`](super::InferenceContext) keeps of the
//! calls, lambdas, reads and conversions of its body.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_diagnostics::Diagnostic;
use vlie_hir_queries::{BindingId, ClassImplicitParams, ExprId, FunctionLoc, InferenceResult};
use vlie_salsa::TypeId;
use vlie_type_model::{InferTy, Type};

/// Resolved kind and adaptation state of a Kotlin callable reference
/// (`::f`, `x::f`, `T::f`), used when lifting an unadapted reference to its
/// reflective `KFunctionN` / `KPropertyN` / `KMutablePropertyN` class.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CallableRefMeta {
    /// `Some(mutable)` for property references, `None` for functions and constructors.
    pub property_mutable: Option<bool>,
    /// Whether the reference used callable-reference adaptation (omitted
    /// defaults, `vararg` expansion, `Unit` coercion, or `suspend` conversion),
    /// which prevents lifting to a reflective `KFunctionN` / `KPropertyN` type.
    pub adapted: bool,
    /// Whether the selected extension declaration accepts a nullable receiver
    /// (suppressing `K12011` on a bound nullable receiver such as `s::ext`).
    pub accepts_nullable_receiver: bool,
}

/// Conditional narrowings implied by a Kotlin call's `returns(...) implies`
/// contract, keyed by the call's `ExprId` on [`crate::InferenceContext`].
#[derive(Clone, Default)]
pub struct CallContractNarrowings<'db> {
    /// Facts implied when the call returns `true` (`returns(true) implies ...`).
    pub on_true: Vec<(
        vlie_hir_queries::NarrowTarget<'db>,
        vlie_hir_queries::Narrowing<'db>,
    )>,
    /// Facts implied when the call returns `false` (`returns(false) implies ...`).
    pub on_false: Vec<(
        vlie_hir_queries::NarrowTarget<'db>,
        vlie_hir_queries::Narrowing<'db>,
    )>,
    /// Facts implied when the call returns `null` (`returns(null) implies ...`).
    pub on_null: Vec<(
        vlie_hir_queries::NarrowTarget<'db>,
        vlie_hir_queries::Narrowing<'db>,
    )>,
    /// Facts implied when the call returns non-null (`returnsNotNull() implies ...`).
    pub on_not_null: Vec<(
        vlie_hir_queries::NarrowTarget<'db>,
        vlie_hir_queries::Narrowing<'db>,
    )>,
}

impl<'db> CallContractNarrowings<'db> {
    pub fn is_empty(&self) -> bool {
        self.on_true.is_empty()
            && self.on_false.is_empty()
            && self.on_null.is_empty()
            && self.on_not_null.is_empty()
    }
}

/// Deferred lambda waiting for more type info before its body can be inferred.
pub struct DeferredLambda<'db> {
    pub expr_id: ExprId<'db>,
    /// Number of times this lambda has been re-visited; capped at 2.
    pub visit_count: u8,
    /// Smart-cast facts active where the lambda was written, so Phase 2 does
    /// not inherit guards established later in the enclosing body.
    pub entry: vlie_inference_flow_facts::FlowNodeId,
}

/// A local return's edge, which may have to pass through an active finally.
pub struct LambdaReturnExit {
    pub try_depth: usize,
    pub node: vlie_inference_flow_facts::FlowNodeId,
    pub through_finally: bool,
}

/// Active local-return accumulator for one lambda or anonymous function body
/// currently on the inference walk stack.
pub struct LambdaReturnFrame<'db> {
    pub lambda: ExprId<'db>,
    pub scope: vlie_hir_queries::ReturnScope,
    /// What is expected of the callable's results.
    pub target: Expected<'db>,
    /// The invocation bound of this callable, if its parameter has one.
    pub invocation: Option<vlie_binary_declarations::InvocationKind>,
    /// Pending graph edges of local returns targeting this callable.
    pub return_exits: Vec<LambdaReturnExit>,
    /// Each local return's value expression and type (`Unit` for a bare return).
    pub returns: Vec<(Option<ExprId<'db>>, InferTy<'db>)>,
}

/// The value-producing exit expressions recorded for one Kotlin lambda or
/// anonymous function, owned by that callable via return-frame resolution.
#[derive(Clone, Debug)]
pub struct LambdaValueExits<'db> {
    /// Expressions carried by explicit `return` / `return@label` statements
    /// targeting this callable.
    pub returns: Vec<ExprId<'db>>,
    /// Normal-exit tail expressions of this callable's body (excluding
    /// diverging branches and nested lambdas).
    pub tails: Vec<ExprId<'db>>,
    /// Expected return type recorded on the callable's return frame, used as a
    /// fallback when `lambda_targets` has no resolved entry.
    pub frame_target: Option<InferTy<'db>>,
}

/// The receiver a Kotlin function literal's body has, and the literal.
#[derive(Copy, Clone, Debug)]
pub struct LambdaReceiver<'db> {
    /// The function literal.
    pub lambda: vlie_hir_queries::ExprId<'db>,
    /// The receiver's type.
    pub ty: Type<'db>,
}

/// What the context of an expression says of the type it should have.
#[derive(Clone, Debug, Default)]
pub enum Expected<'db> {
    /// Nothing: the expression stands on its own, as the initializer of a
    /// local without a written type does.
    #[default]
    Nothing,
    /// Nothing, and the expression decides this variable: the result of a
    /// Kotlin declaration that writes no type.
    Inferred(InferTy<'db>),
    /// This type, or a variable another expression decides.
    Type(InferTy<'db>),
    /// An inference hint for a Java condition. It informs a generic call
    /// without establishing an assignment or invocation context.
    Hint(InferTy<'db>),
    /// The common inputs of an overloaded Kotlin call's lambda parameter.
    /// Its result is inferred without a target from any one overload.
    CallbackInputs(Arc<CallbackInputs<'db>>),
    /// A type that inference couldn't tell, such as the parameter of a call
    /// that resolves to no function.
    Unknown,
}

impl<'db> Expected<'db> {
    /// What the call an argument belongs to expects of it, `None` where the
    /// call doesn't say.
    pub fn of_argument(ty: Option<InferTy<'db>>) -> Self {
        ty.map_or(Self::Unknown, Self::Type)
    }

    /// The complete type expected, if one is known.
    pub fn ty(&self) -> Option<&InferTy<'db>> {
        match self {
            Self::Inferred(ty) | Self::Type(ty) | Self::Hint(ty) => Some(ty),
            Self::Nothing | Self::Unknown | Self::CallbackInputs(_) => None,
        }
    }

    /// A target supplied by an assignment or invocation context, as a Java
    /// poly expression requires (JLS 15.2). A hint or inferred result alone
    /// does not establish such a context.
    pub fn conversion_target(&self) -> Option<&InferTy<'db>> {
        match self {
            Self::Type(ty) => Some(ty),
            _ => None,
        }
    }
}

/// Input types on which potentially applicable extension overloads agree, without a
/// result target. Shared by the call scheduler and the lambda's walk step.
#[derive(Clone, Debug)]
pub struct CallbackInputs<'db> {
    /// The common receiver.
    pub receiver: Option<Type<'db>>,
    /// The common value parameters.
    pub params: Box<[Type<'db>]>,
    /// Whether the shared input shape belongs to a suspending function.
    pub suspend: bool,
}

impl<'db> From<Option<InferTy<'db>>> for Expected<'db> {
    /// The type a declaration writes, `None` when it writes none.
    fn from(written: Option<InferTy<'db>>) -> Self {
        written.map_or(Self::Nothing, Self::Type)
    }
}

/// What a lambda whose body the walk is typing inline knows of its function
/// type before the body ran, which its step reads once the body is typed.
pub enum LambdaFrame<'db> {
    /// The parameter types are known independently of a result target.
    Explicit {
        /// The receiver the expected function type gives.
        receiver: Option<Type<'db>>,
        /// The known parameter types, in order.
        params: Vec<Type<'db>>,
        /// The written return type.
        declared_ret: Option<InferTy<'db>>,
        /// The expected return type a postponed binding is recorded against.
        postponed_target: Option<Type<'db>>,
        /// Whether the expected function type is `suspend`, which a Kotlin
        /// lambda literal takes from it.
        suspend: bool,
    },
    /// The parameter types come from an expected function type.
    FunctionType {
        /// The expected function type's receiver.
        receiver: Option<Type<'db>>,
        /// The expected function type's parameter types, in order.
        params: Vec<Type<'db>>,
        /// The expected function type's result.
        ret: Type<'db>,
        /// Whether the expected function type is a `suspend` one.
        suspend: bool,
    },
    /// The lambda converts to an expected functional interface, whose type
    /// it records: its parameter types come from the interface, or, for a
    /// Kotlin lambda whose parameter types are written or that has none,
    /// from what is written.
    Sam {
        /// The functional interface type.
        target: Type<'db>,
        /// Its function type's result.
        ret: Type<'db>,
    },
}

/// What overload selection decided about the member a Java invocation
/// invokes (JLS 15.12.2).
#[derive(Clone)]
pub struct Invocation<'db> {
    /// The invocation takes its descriptor from this call site (JLS 15.12.3).
    pub polymorphic_signature: bool,
    /// The selected member, as (owner TypeId, member_index).
    pub member: (vlie_salsa::TypeId<'db>, u32),
    /// The element type of the varargs array a variable-arity invocation
    /// creates (JLS 15.12.2.4, 15.12.4.2), with the receiver's type
    /// arguments substituted and the method's own type parameters still
    /// open; `None` for a fixed-arity invocation.
    pub vararg_element: Option<Type<'db>>,
    /// The owner of the selected method's own type parameters, when its
    /// parameter types name them.
    pub method_type_params: Option<vlie_salsa::TypeId<'db>>,
    /// Selected formal types, retained only for an opt-in lowering consumer.
    pub signature_parameters: Option<Box<[Type<'db>]>>,
    /// Selected return type before method type argument substitution.
    pub signature_result: Option<Type<'db>>,
    /// Each argument that applied only by an unchecked conversion (JLS
    /// 5.1.9), with the formal parameter type it met, receiver's type
    /// arguments substituted and the method's own type parameters still
    /// open. Any one makes the invocation unchecked (JLS 15.12.2.6).
    pub unchecked_args: Vec<(ExprId<'db>, Type<'db>)>,
    /// Whether a type argument applicability inference chose meets its
    /// type parameter's declared bound only by an unchecked conversion,
    /// which also makes the invocation unchecked (javac's incorporation
    /// checks bounds with `isSubtypeUnchecked`).
    pub unchecked_bound: bool,
}

impl Invocation<'_> {
    /// Whether the invocation applies only by an unchecked conversion (JLS
    /// 15.12.2.6), of an argument or of an inferred type argument against
    /// its bound.
    pub fn is_unchecked(&self) -> bool {
        !self.unchecked_args.is_empty() || self.unchecked_bound
    }
}

/// The stability report of a read of an unstable member property, with the
/// type the read has without its smart cast. A use that takes that type, such
/// as `val s = b.name`, drops the report.
#[derive(Clone, Debug)]
pub struct UnstableSmartcast<'db> {
    pub declared: Type<'db>,
    pub report: Diagnostic,
}

/// A lexical environment supplied by an enclosing body's capture validation.
/// This owns the result and the typed capture relation independently of
/// the inference context that produced them.
#[derive(Clone)]
pub struct LexicalEnvironment<'db> {
    pub result: Arc<InferenceResult<'db>>,
    pub captures: Arc<crate::refinements::CapturedLocals<'db>>,
}

/// Lexical facts of a still-attributed body supplied to a local class's
/// private postponed-constraint pass. Unlike `LexicalEnvironment`, these
/// types may refer to open variables in the shared PCLA namespace. This
/// frame is never returned from an inference query.
pub struct LivePclaFrame<'db> {
    pub bindings: FxHashMap<BindingId<'db>, Type<'db>>,
    pub receivers:
        FxHashMap<vlie_hir_queries::ScopeIdx<'db>, vlie_hir_queries::LambdaReceiverEntry<'db>>,
    pub class: vlie_hir_queries::InnerClass,
    pub facts: vlie_hir_queries::Facts<'db>,
    pub aliases: vlie_hir_queries::ValueAliases<'db>,
    pub implicit_params: Option<ClassImplicitParams<'db>>,
}

/// The selected getter result of a generic delegate's declared class and
/// the property's written type. Factory inference reduces the former as a
/// subtype of the latter, in the same system as its actual arguments.
pub struct DelegateConstraint<'db> {
    pub base: TypeId<'db>,
    pub getter_result: Type<'db>,
    pub property_type: Type<'db>,
}

/// A deferred `K17005`/`K17006` stability check for a narrowed local
/// read whose variable has closure writes in the body, settled at
/// [`crate::InferenceContext::fixup_with_lowering_facts`] once
/// `in_place_closures` covers every call in the
/// body.
#[derive(Clone, Debug)]
pub struct PendingLocalSmartcast<'db> {
    /// Original read, even when a value-producing assertion carries the check.
    pub read_expr: ExprId<'db>,
    /// The body declaring the read's local.
    pub owner: FunctionLoc<'db>,
    pub binding: vlie_hir_queries::BindingId<'db>,
    pub read: crate::refinements::LocalRead<'db>,
    pub kind: vlie_diagnostics::DiagnosticKind,
    pub declared: Type<'db>,
    pub narrowed: Type<'db>,
    pub recorded_smart_cast: bool,
    /// Set when the read's consumer already accepts the declared type, so
    /// `fixup` still removes any `smart_casts` marker if the read is unstable
    /// without emitting `K17005`.
    pub suppress_diagnostic: bool,
}

/// A narrowed type available only through a stability check. A consumer that
/// fails on the declared type but succeeds on `narrowed` demands the check.
/// One that takes the declared type stays silent
/// (`MemberTypeTestWithoutASmartcast.kt`). An expression that takes its value
/// from several reads, as a branching one does, has a check for each.
#[derive(Clone, Debug)]
pub struct UnstableTypeTest<'db> {
    pub narrowed: Type<'db>,
    pub demands: smallvec::SmallVec<[SmartcastDemand<'db>; 1]>,
}

/// The stability check to make when a consumer needs a tested type.
#[derive(Clone, Debug)]
pub enum SmartcastDemand<'db> {
    /// A member property, whose smart cast isn't stable.
    Member(UnstableSmartcast<'db>),
    /// A local that a closure writes.
    /// [`crate::InferenceContext::fixup_with_lowering_facts`] tells whether
    /// its smart cast is stable.
    Local(PendingLocalSmartcast<'db>),
}

impl<'db> SmartcastDemand<'db> {
    /// The type the read has without its smart cast.
    pub fn declared(&self) -> Type<'db> {
        match self {
            Self::Member(cast) => cast.declared,
            Self::Local(local) => local.declared,
        }
    }

    /// The check for an expression that excludes null from the value of the
    /// read.
    pub fn non_null(
        mut self,
        db: &'db dyn vlie_salsa::Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
    ) -> Self {
        match &mut self {
            Self::Member(cast) => {
                cast.declared =
                    vlie_type_hierarchy::kotlin_nullability::non_null(db, view, cast.declared);
            }
            Self::Local(local) => {
                local.declared =
                    vlie_type_hierarchy::kotlin_nullability::non_null(db, view, local.declared);
                local.narrowed =
                    vlie_type_hierarchy::kotlin_nullability::non_null(db, view, local.narrowed);
            }
        }
        self
    }
}

/// Deferred Kotlin assignability check recorded while an expression still
/// carries a postponed PCLA inference variable.
#[derive(Copy, Clone, Debug)]
pub struct DeferredAssignability<'db> {
    pub expr: ExprId<'db>,
    pub actual: Type<'db>,
    pub expected: Type<'db>,
    pub kind: DeferredAssignabilityKind<'db>,
}

/// The selected use that owns a postponed assignability diagnostic.
#[derive(Copy, Clone, Debug)]
pub enum DeferredAssignabilityKind<'db> {
    Assignment,
    Argument(ExprId<'db>),
}

/// Selected Kotlin invocation or constructor fact retained for lowering.
#[derive(Clone)]
pub struct KotlinInvocationFact<'db> {
    pub member: (vlie_salsa::TypeId<'db>, u32),
    pub is_constructor: bool,
    pub vararg_element: Option<Type<'db>>,
    /// Formals in declaration order when argument mapping did not project them.
    pub signature_parameters: Option<Box<[Type<'db>]>>,
    /// Result when a convention call is attributed separately from its enclosing expression.
    pub signature_result: Option<Type<'db>>,
    /// The selected extension receiver type, when there is one.
    pub extension_receiver: Option<Type<'db>>,
    /// Whether the selected Kotlin function is suspending.
    pub suspend: bool,
    /// The invocation waits for joint inference to publish its instantiation.
    pub awaits_completion: bool,
}

/// Validated value-conversion target recorded at an owning assignment/return
/// site.
#[derive(Copy, Clone)]
pub struct ValidConversion<'db> {
    pub target: Type<'db>,
    pub constant_narrowing: bool,
}

/// What the enclosing method/constructor expects of a `return` statement.
#[derive(Clone)]
pub enum ReturnExpectation<'db> {
    /// A `void` method or a constructor: `return;` is fine, `return e;` is not.
    Void,
    /// A value-returning method: `return;` is missing a value.
    Value(Type<'db>),
    /// Unknown (a lambda, a Kotlin function, or an unresolved signature) — no
    /// return-value diagnostics are produced.
    Unknown,
}
