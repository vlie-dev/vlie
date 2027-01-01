// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-body mutable inference context and fixup.

mod detached;
mod env;
mod fixup;

pub use detached::is_subtype_in_scope;
pub use fixup::{branch_result_is_postponed, cmp_narrow_target, ground, switch_results};
pub use vlie_ty_base::owner_subst::{rename_owner_type_params, substitute_owner_type_params};
pub use vlie_ty_base::platform_reading::canonicalize_type_in_view;
pub use vlie_ty_hierarchy::type_resolve::{
    BodyTypeName, EnclosingTypeParams, LocalTypeLookup, class_type, enclosing_type_of,
    enclosing_type_of_ref, primitive_type, resolve_classfile_type_ref, resolve_signature_type_arg,
    resolve_type_ref_impl, resolve_type_ref_with_optional_type_params_scoped,
    resolve_type_ref_with_owner, resolve_type_ref_with_type_params,
    resolve_type_ref_with_type_params_scoped, substitute_enclosing, type_args_as_types,
};

use std::cell::OnceCell;
use std::sync::Arc;

use la_arena::ArenaMap;
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_diagnostics::Diagnostic;
use vlie_hir::{
    BindingId, BodyWithSourceMap, CapturedIt, ClassImplicitParams, ExprId, FunctionLoc,
    ImplicitParam, InferenceResult, ParameterlessLambda, TypeName, TypeRefSource,
};
use vlie_resolve::FileImportMap;
use vlie_salsa::{Db, FileId, TypeId};
use vlie_ty_base::table::InferenceTable;
use vlie_types::{InferTy, InferVarId, Nullability, PrimitiveType, Type, TypeKind};

use crate::pcla::Pcla;
use crate::refinements::InferenceFlow;
use crate::state::{
    ChangedSignatures, DiamondSelection, ImplicitIt, InferenceStage, JavaProperty, NestedCall,
    ReceiverSelection, ReferenceSite, ReferencedMethod,
};
use crate::utils::substitute_solved_infer_vars;

/// The declaration of each owner a resolution names, read once per
/// inference.
pub type MemberKinds<'db> = FxHashMap<vlie_salsa::TypeId<'db>, Arc<vlie_def::TypeDecl>>;

/// The `DefId` of member `member_index` of `tid`, kinded by what the member
/// declares: a call to a constructor is a `Constructor`, and a Kotlin
/// property read as a field is a `Property`, so one symbol has one `DefId`
/// whichever expression reached it. A member the owner doesn't list keeps
/// the kind the expression implies.
pub fn member_def_id<'db>(
    db: &'db dyn Db,
    from: FileId,
    members: &mut MemberKinds<'db>,
    tid: vlie_salsa::TypeId<'db>,
    member_index: u32,
    implied: impl FnOnce(vlie_hir::MemberId<'db>) -> vlie_hir::DefKind<'db>,
) -> vlie_hir::DefId<'db> {
    use vlie_def::MemberDeclKind;
    use vlie_hir::DefKind;

    let id = vlie_hir::MemberId::new(tid, member_index);
    if let Some(items) = vlie_hir::local_or_anon_members(db, tid) {
        let kind = match items.get(member_index as usize) {
            Some(vlie_def::MemberItem::Method(_)) => DefKind::Function(id),
            Some(vlie_def::MemberItem::Constructor(_)) => DefKind::Constructor(id),
            Some(vlie_def::MemberItem::Property(_)) => DefKind::Property(id),
            Some(vlie_def::MemberItem::Field(_) | vlie_def::MemberItem::EnumConstant(_)) => {
                DefKind::Field(id)
            }
            _ => implied(id),
        };
        return vlie_hir::DefId::new(kind);
    }
    let declared = members
        .entry(tid)
        .or_insert_with(|| vlie_def::type_decl_from(db, from, tid));
    let kind = match declared.member(db, member_index) {
        Some(m) => match m.kind {
            MemberDeclKind::Method { .. } => DefKind::Function(id),
            MemberDeclKind::Constructor { .. } => DefKind::Constructor(id),
            MemberDeclKind::Property { .. } => DefKind::Property(id),
            MemberDeclKind::Field { .. } | MemberDeclKind::EnumConstant => DefKind::Field(id),
        },
        None => implied(id),
    };
    vlie_hir::DefId::new(kind)
}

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
/// contract, keyed by the call's `ExprId` on [`InferenceContext`].
#[derive(Default)]
pub struct CallContractNarrowings<'db> {
    /// Facts implied when the call returns `true` (`returns(true) implies ...`).
    pub on_true: Vec<(vlie_hir::NarrowTarget<'db>, vlie_hir::Narrowing<'db>)>,
    /// Facts implied when the call returns `false` (`returns(false) implies ...`).
    pub on_false: Vec<(vlie_hir::NarrowTarget<'db>, vlie_hir::Narrowing<'db>)>,
    /// Facts implied when the call returns `null` (`returns(null) implies ...`).
    pub on_null: Vec<(vlie_hir::NarrowTarget<'db>, vlie_hir::Narrowing<'db>)>,
    /// Facts implied when the call returns non-null (`returnsNotNull() implies ...`).
    pub on_not_null: Vec<(vlie_hir::NarrowTarget<'db>, vlie_hir::Narrowing<'db>)>,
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
    pub entry: crate::refinements::FlowNodeId,
}

/// A local return's edge, which may have to pass through an active finally.
pub struct LambdaReturnExit {
    pub try_depth: usize,
    pub node: crate::refinements::FlowNodeId,
    pub through_finally: bool,
}

/// Active local-return accumulator for one lambda or anonymous function body
/// currently on the inference walk stack.
pub struct LambdaReturnFrame<'db> {
    pub lambda: ExprId<'db>,
    pub scope: vlie_hir::ReturnScope,
    /// What is expected of the callable's results.
    pub target: Expected<'db>,
    /// The invocation bound of this callable, if its parameter has one.
    pub invocation: Option<vlie_def::InvocationKind>,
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
    pub lambda: vlie_hir::ExprId<'db>,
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
            Self::Inferred(ty) | Self::Type(ty) => Some(ty),
            Self::Nothing | Self::Unknown | Self::CallbackInputs(_) => None,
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
#[derive(Debug)]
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
    pub receivers: FxHashMap<vlie_hir::ScopeIdx<'db>, vlie_hir::LambdaReceiverEntry<'db>>,
    pub class: vlie_hir::InnerClass,
    pub facts: vlie_hir::Facts<'db>,
    pub aliases: vlie_hir::ValueAliases<'db>,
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

/// A deferred `K17005`/`K17006` stability check for a narrowed local read whose
/// variable has closure writes in the body, settled at [`InferenceContext::fixup`]
/// once [`InferenceContext::in_place_closures`] covers every call in the body.
#[derive(Debug)]
pub struct PendingLocalSmartcast<'db> {
    /// Original read, even when a value-producing assertion carries the check.
    pub read_expr: ExprId<'db>,
    /// The body declaring the read's local.
    pub owner: FunctionLoc<'db>,
    pub binding: vlie_hir::BindingId<'db>,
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
#[derive(Debug)]
pub struct UnstableTypeTest<'db> {
    pub narrowed: Type<'db>,
    pub demands: smallvec::SmallVec<[SmartcastDemand<'db>; 1]>,
}

/// The stability check to make when a consumer needs a tested type.
#[derive(Debug)]
pub enum SmartcastDemand<'db> {
    /// A member property, whose smart cast isn't stable.
    Member(UnstableSmartcast<'db>),
    /// A local that a closure writes. [`InferenceContext::fixup`] tells
    /// whether its smart cast is stable.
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
        view: vlie_def::ClassViewKey<'db>,
    ) -> Self {
        match &mut self {
            Self::Member(cast) => {
                cast.declared =
                    vlie_ty_hierarchy::kotlin_nullability::non_null(db, view, cast.declared);
            }
            Self::Local(local) => {
                local.declared =
                    vlie_ty_hierarchy::kotlin_nullability::non_null(db, view, local.declared);
                local.narrowed =
                    vlie_ty_hierarchy::kotlin_nullability::non_null(db, view, local.narrowed);
            }
        }
        self
    }
}

/// In-progress mutable accumulator for the inference walk.
pub struct InProgressResult<'db> {
    /// Inferred `InferTy` per expression, filled during the walk.
    pub expr_tys: ArenaMap<ExprId<'db>, InferTy<'db>>,
    /// Concrete contextual types of untyped Kotlin integer constants.
    pub contextual_integer_types: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Selected dispatch receiver types of Kotlin instance member accesses.
    pub dispatch_receiver_types: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Navigation facts of schemas declared by a call in this body.
    pub schema_sources: FxHashMap<ExprId<'db>, vlie_hir::SchemaSources<'db>>,
    /// Call expression → resolved definition.
    pub call_resolutions: ArenaMap<ExprId<'db>, Option<(vlie_salsa::TypeId<'db>, u32)>>,
    /// Calls without a uniquely selected overload, for navigation.
    pub call_candidates: FxHashMap<ExprId<'db>, Vec<vlie_resolve::ResolvedName<'db>>>,
    /// The implicit receiver that dispatches the member extension of a
    /// generic class that the call selects, for the DSL-marker restriction.
    pub dispatch_receivers: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Receiver candidates rejected before a later Kotlin scope is considered.
    pub refused_call_candidates: FxHashMap<ExprId<'db>, Vec<vlie_resolve::ResolvedName<'db>>>,
    /// Kotlin calls reported because no candidate takes their arguments, whose
    /// recovery candidate has nothing more to report.
    pub reported_calls: FxHashSet<ExprId<'db>>,
    /// Path expression → resolved definition.
    pub path_resolutions: ArenaMap<ExprId<'db>, vlie_resolve::ResolvedName<'db>>,
    /// Field access expression → (owner TypeId, member_index).
    pub field_resolutions: ArenaMap<ExprId<'db>, Option<(vlie_salsa::TypeId<'db>, u32)>>,
    /// Method reference expression → (owner TypeId, member_index).
    pub method_ref_resolutions: ArenaMap<ExprId<'db>, Option<(vlie_salsa::TypeId<'db>, u32)>>,
    /// Constructor invocation in Java or Kotlin → the selected constructor,
    /// as (owner TypeId, member_index).
    pub constructor_resolutions: FxHashMap<ExprId<'db>, (TypeId<'db>, u32)>,
    /// See [`vlie_hir::InferenceExtras::delegated_constructors`].
    pub delegated_constructors: FxHashMap<ExprId<'db>, (TypeId<'db>, u32)>,
    /// Java method invocation, class instance creation or explicit
    /// constructor invocation → what overload selection decided about the
    /// member it invokes.
    pub invocations: FxHashMap<ExprId<'db>, Invocation<'db>>,
    /// Java value in an assignment context (JLS 5.2) → the type it converts
    /// to: a local's initializer, an assignment's value, a field's
    /// initializer, a `return` value, a lambda's result and an array
    /// initializer's element, with each operand of a reference conditional
    /// on its own. A value checked again, as a lambda body re-typed once its
    /// target is known is, keeps the last target.
    pub assignment_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Java unbound method reference → whether it searches a raw type for
    /// the instance method it denotes (JLS 15.13.1), as its last typing
    /// against a function type decided.
    pub raw_method_ref_qualifiers: FxHashMap<ExprId<'db>, bool>,
    /// Generic method invocation → the owner of the method's type
    /// parameters and the type arguments inference solved for them.
    pub method_type_args: FxHashMap<ExprId<'db>, (vlie_salsa::TypeId<'db>, Vec<Type<'db>>)>,
    /// Type-ref resolutions for cast / type-check / new / array / lambda-return expressions.
    pub type_ref_resolutions: FxHashMap<TypeRefSource<'db>, Type<'db>>,
    /// See [`vlie_hir::InferenceResult::type_names`]. An expression recorded as
    /// a [`TypeName::Type`] is a **static type reference** (a classifier name
    /// used as a qualifier, e.g. `Outer` in `Outer.Nested` or the inner
    /// `Outer.Inner` in `Outer.Inner.Nested`) rather than an instance value,
    /// which tells a static nested-type access apart from an instance one
    /// (`o.Nested`).
    pub type_names: FxHashMap<ExprId<'db>, TypeName<'db>>,
    /// Call expressions structurally resolved to the function that contains them
    /// — see [`vlie_hir::InferenceResult::self_recursive_calls`].
    pub self_recursive_calls: FxHashSet<ExprId<'db>>,
    /// See [`vlie_hir::InferenceResult::anonymous_creation_throws`].
    pub anonymous_creation_throws: FxHashMap<u32, Option<Box<[vlie_salsa::TypeId<'db>]>>>,
    /// See [`vlie_hir::InferenceResult::anonymous_supertypes`].
    pub anonymous_supertypes: FxHashMap<u32, Type<'db>>,
    /// Collected diagnostics, using the shared pipeline-wide type directly.
    pub diagnostics: Vec<Diagnostic>,
    /// The K17001-K17004/K17007 report each Kotlin read of an unstable member
    /// property under a narrowing makes, keyed by the read, until its consumer
    /// shows whether it needs the smart cast; one no consumer settles is
    /// reported.
    pub unstable_smartcasts: FxHashMap<ExprId<'db>, UnstableSmartcast<'db>>,
    /// Unstable member reads and assertion results whose tested type is
    /// available for a consumer that needs it, and the branching expressions
    /// that take their value from them.
    pub unstable_type_tests: FxHashMap<ExprId<'db>, UnstableTypeTest<'db>>,
    /// `K17005`/`K17006` checks whose stability depends on full-body
    /// `in_place_closures` classification, keyed by the read. A consumer can
    /// settle a `K17005` before `fixup`.
    pub pending_local_smartcasts: FxHashMap<ExprId<'db>, PendingLocalSmartcast<'db>>,
}

impl<'db> InProgressResult<'db> {
    pub fn new() -> Self {
        InProgressResult {
            expr_tys: ArenaMap::default(),
            contextual_integer_types: FxHashMap::default(),
            dispatch_receiver_types: FxHashMap::default(),
            schema_sources: FxHashMap::default(),
            call_resolutions: ArenaMap::default(),
            call_candidates: FxHashMap::default(),
            dispatch_receivers: FxHashMap::default(),
            refused_call_candidates: FxHashMap::default(),
            reported_calls: FxHashSet::default(),
            path_resolutions: ArenaMap::default(),
            field_resolutions: ArenaMap::default(),
            method_ref_resolutions: ArenaMap::default(),
            constructor_resolutions: FxHashMap::default(),
            delegated_constructors: FxHashMap::default(),
            invocations: FxHashMap::default(),
            assignment_targets: FxHashMap::default(),
            raw_method_ref_qualifiers: FxHashMap::default(),
            method_type_args: FxHashMap::default(),
            type_ref_resolutions: FxHashMap::default(),
            type_names: FxHashMap::default(),
            self_recursive_calls: rustc_hash::FxHashSet::default(),
            anonymous_creation_throws: FxHashMap::default(),
            anonymous_supertypes: FxHashMap::default(),
            unstable_smartcasts: FxHashMap::default(),
            unstable_type_tests: FxHashMap::default(),
            pending_local_smartcasts: FxHashMap::default(),
            diagnostics: Vec::new(),
        }
    }

    /// Demand a tested type after the declared type failed the consumer.
    pub fn require_type_test(&mut self, test: UnstableTypeTest<'db>) {
        self.require_smartcasts(test.demands);
    }

    /// Make the stability checks `demands`. That of a local waits for `fixup`.
    pub fn require_smartcasts(&mut self, demands: impl IntoIterator<Item = SmartcastDemand<'db>>) {
        for demand in demands {
            match demand {
                SmartcastDemand::Member(cast) => self.diagnostics.push(cast.report),
                SmartcastDemand::Local(pending) => {
                    self.pending_local_smartcasts
                        .insert(pending.read_expr, pending);
                }
            }
        }
    }

    pub fn record_expr(&mut self, id: ExprId<'db>, ty: InferTy<'db>) {
        self.expr_tys.insert(id, ty);
    }

    /// Record that `id` is the name of the type `tid`, a static type
    /// reference.
    pub fn record_type_name(&mut self, id: ExprId<'db>, tid: TypeId<'db>) {
        self.type_names.insert(id, TypeName::Type(tid));
    }

    /// The type that `id` is the name of, if it is a static type reference.
    pub fn type_name(&self, id: ExprId<'db>) -> Option<TypeId<'db>> {
        match self.type_names.get(&id) {
            Some(TypeName::Type(tid)) => Some(*tid),
            _ => None,
        }
    }

    /// Whether `id` is a static type reference: a type's name, not a value.
    pub fn is_type_name(&self, id: ExprId<'db>) -> bool {
        matches!(self.type_names.get(&id), Some(TypeName::Type(_)))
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

/// A local identity that must remain stable for an excluded `when` value.
type RuledOutLocal<'db> = (
    FunctionLoc<'db>,
    vlie_hir::BindingId<'db>,
    crate::refinements::LocalRead<'db>,
);

/// Per-function inference state.
///
/// Created at the start of `inference`, drives the three-phase walk, and
/// consumed by `fixup()` to produce the final `InferenceResult`.
pub struct InferenceContext<'db> {
    pub db: &'db dyn Db,
    /// The file of the body, whose compilation's view every library
    /// declaration the walk reads comes through (ADR-0571).
    pub file: FileId,
    /// The view of `file`'s compilation, which every read of a library
    /// class's shape takes (ADR-0620).
    pub view: vlie_def::ClassViewKey<'db>,
    pub func: FunctionLoc<'db>,
    /// Keeps the Arc alive so body/scopes remain valid.
    pub bwsm: Arc<BodyWithSourceMap<'db>>,
    /// The syntax sites of `bwsm`, read on the first [`Self::sites`] call, so
    /// a walk that reports nothing at a site never records them (ADR-0862).
    pub sites: OnceCell<Arc<vlie_hir::BodySites<'db>>>,
    /// The expressions whose member another expression of the body names,
    /// collected on the first [`Self::is_receiver`] call.
    receivers: OnceCell<FxHashSet<ExprId<'db>>>,
    /// The constants of the body's `case` labels, collected on the first
    /// [`Self::is_case_constant`] call.
    case_constants: OnceCell<FxHashSet<ExprId<'db>>>,
    /// The owners of the type variables rigid in `func`, computed on the
    /// first `walk::resolve::rigid_type_param_owners` call: they depend on
    /// `func` alone, which a context never changes.
    pub rigid_owners: OnceCell<Arc<FxHashSet<vlie_salsa::TypeId<'db>>>>,
    pub file_import_map: Arc<FileImportMap<'db>>,
    pub table: InferenceTable<'db>,
    pub in_progress: InProgressResult<'db>,
    pub refinements: InferenceFlow<'db>,
    /// Expected return type of the function being inferred.
    pub return_ty: InferTy<'db>,
    /// Stack of expected types pushed by bidirectional context (call args, assignments).
    pub expected_stack: Vec<Expected<'db>>,
    /// What a `return` in the body currently being walked returns to: the
    /// enclosing method's declared return type, or the innermost lambda's.
    /// Separate from `expected_stack` because a Java block hides the expected
    /// type from its statements, and a `return` statement still needs it.
    pub return_targets: Vec<Option<InferTy<'db>>>,
    /// What a `yield` in the switch-expression arm currently being walked
    /// yields to: the switch expression's own target.
    pub yield_targets: Vec<Option<InferTy<'db>>>,
    /// Lambdas deferred due to missing param type context.
    pub deferred_lambdas: Vec<DeferredLambda<'db>>,
    /// The Kotlin calls typed against a known expected type.
    pub targeted_calls: FxHashSet<ExprId<'db>>,
    /// The return type of each lambda's target function type, as the last
    /// typing of the lambda saw it, for the congruence check after inference.
    pub lambda_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    /// The owned value-producing exit expressions (explicit targeted returns
    /// and normal-exit tails) recorded for each Kotlin lambda or anonymous
    /// function when its body finishes.
    pub lambda_value_exits: FxHashMap<ExprId<'db>, LambdaValueExits<'db>>,
    /// Each lambda argument attributed against its generic invocation's
    /// parameter as the invocation's completion instantiated it, with that
    /// invocation: javac checks such a lambda while it infers the
    /// invocation, so what its body gets wrong is reported at the
    /// invocation (`infer.no.conforming.assignment.exists`).
    pub lambda_inference_sites: FxHashMap<ExprId<'db>, ExprId<'db>>,
    /// The functional interface type each lambda and method reference was
    /// last typed against, for the checks that read its target type itself,
    /// such as whether it is serializable.
    pub functional_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    /// The lambdas and method references whose target type is serializable,
    /// which the serializable-access check finds and the result carries.
    pub serializable_functions: FxHashSet<ExprId<'db>>,
    /// See [`vlie_hir::InferenceResult::compound_assign_operator`].
    pub compound_assign_operators: FxHashMap<ExprId<'db>, vlie_hir::CompoundAssignOperator>,
    /// The result of each Kotlin call whose own type arguments hold a
    /// captured type, before the published type approximates it.
    pub captured_results: FxHashMap<ExprId<'db>, Type<'db>>,
    /// The places that the conditions of the entries typed so far wrote, by
    /// the `when` whose subject they test.
    pub condition_writes: FxHashMap<ExprId<'db>, FxHashSet<crate::refinements::NarrowTarget<'db>>>,
    /// See [`vlie_hir::InferenceExtras::ruled_out`].
    pub ruled_out: FxHashMap<ExprId<'db>, Box<[vlie_hir::Narrowing<'db>]>>,
    /// The `when`s of `ruled_out` whose subject is a local that a closure
    /// writes, with the body declaring it and the read that has to be
    /// stable.
    pub ruled_out_locals: FxHashMap<ExprId<'db>, SmallVec<[RuledOutLocal<'db>; 2]>>,
    /// The function each Kotlin operator calls, see
    /// [`vlie_hir::InferenceResult::operator_resolutions_of`].
    pub operator_resolutions: FxHashMap<ExprId<'db>, (TypeId<'db>, u32)>,
    /// The property of a Java getter each expression reads, which a write to
    /// the expression takes the setter from.
    pub java_properties: FxHashMap<ExprId<'db>, JavaProperty<'db>>,
    /// See [`vlie_hir::InferenceResult::calls_java_property`].
    pub java_property_calls: FxHashSet<ExprId<'db>>,
    /// See [`vlie_hir::InferenceResult::update_setter`].
    pub update_setters: FxHashMap<ExprId<'db>, (TypeId<'db>, u32)>,
    /// The locals a processor plugin makes final (ADR-0688).
    pub final_bindings: FxHashSet<vlie_hir::BindingId<'db>>,
    /// The methods a lookup leaves out, while a call is resolved against a
    /// delegate's type: those the delegate doesn't give its class, because
    /// an excluded type declares them, they are `Object`'s, static or not
    /// public (ADR-0688). Empty outside such a lookup.
    pub hidden_members: FxHashSet<(vlie_salsa::TypeId<'db>, u32)>,
    /// Function and property bodies whose omitted types the Kotlin walk reads.
    /// The context is shared when a reader records a body.
    implicit_returns_read: std::cell::RefCell<FxHashSet<FunctionLoc<'db>>>,
    /// Expressions that read omitted types, with the function or property
    /// body that supplies each. `crate::walk::record_implicit_return_calls`
    /// fills it after resolution.
    pub implicit_return_calls: FxHashMap<ExprId<'db>, vlie_hir::ImplicitReturnRead<'db>>,
    /// The `invoke` operator each Kotlin call of a value reaches. The call
    /// itself resolves to the value its callee names.
    pub invoked_operators: FxHashMap<ExprId<'db>, (TypeId<'db>, u32)>,
    /// The `provideDelegate`, `getValue` and `setValue` that each delegate
    /// expression's property calls.
    pub delegate_operators: FxHashMap<ExprId<'db>, Vec<(TypeId<'db>, u32)>>,
    pub delegate_constraints: FxHashMap<ExprId<'db>, DelegateConstraint<'db>>,
    /// The reads of a Kotlin local that a smart cast applies to.
    pub smart_cast_reads: FxHashSet<ExprId<'db>>,
    /// See [`vlie_hir::InferenceExtras::smart_casts`]. A read typed again
    /// keeps what its last typing decided.
    pub smart_casts: FxHashSet<ExprId<'db>>,
    /// See [`vlie_hir::InferenceExtras::value_callees`], each local with the
    /// body that declares it.
    pub value_callees: FxHashMap<ExprId<'db>, (FunctionLoc<'db>, vlie_hir::BindingId<'db>)>,
    /// Each Java lambda passed as an argument to an invocation that has one
    /// candidate member, whose function type the lambda alone must meet:
    /// javac reports a body that doesn't as that candidate's inapplicability,
    /// at the lambda (`cant.apply.symbol` in its compact form).
    pub lone_candidate_lambdas: FxHashSet<ExprId<'db>>,
    /// Whether a solve keeps the captures its target holds: set while a poly
    /// argument is re-typed against a candidate's parameter, whose captures
    /// belong to the enclosing invocation still being checked (ADR-0541's
    /// lifetime rule). A type solved so is never recorded as an expression's.
    pub keep_target_captures: bool,
    /// The smart casts in force where the body declares each class (see
    /// [`vlie_hir::InferenceResult::class_facts`]).
    pub class_facts: FxHashMap<vlie_hir::InnerClass, vlie_hir::Facts<'db>>,
    /// Value identities that hold when a class is declared.
    pub class_aliases: FxHashMap<vlie_hir::InnerClass, vlie_hir::ValueAliases<'db>>,
    /// Facts of captured places on entry to an anonymous initializer.
    pub initializer_entry: Option<vlie_hir::InitializerFlow<'db>>,
    /// Types bound to locals (binding_id → InferTy).
    pub binding_types: FxHashMap<BindingId<'db>, InferTy<'db>>,
    /// The record component type each nested pattern of a record pattern
    /// matches (see `InferenceResult::record_component_types`).
    pub record_component_types: FxHashMap<vlie_hir::PatId<'db>, Type<'db>>,
    /// The enclosing method/constructor's declared return expectation, for the
    /// `return`-statement value checks (J20004/J20005). Set once at the start of
    /// the body walk.
    pub fn_return: ReturnExpectation<'db>,
    /// Number of enclosing lambda bodies currently being walked. A `return`
    /// inside a lambda returns from the lambda, not the method, so the
    /// `fn_return` checks are suppressed while this is non-zero.
    pub lambda_depth: u32,
    /// One frame per lambda whose body the walk is typing inline, innermost
    /// last, each beside the lambda expression it belongs to.
    pub lambda_frames: Vec<(ExprId<'db>, LambdaFrame<'db>)>,
    /// Active lambda / anonymous-function local-return frames, innermost last.
    pub lambda_return_frames: Vec<LambdaReturnFrame<'db>>,
    /// Implicit Kotlin call-site label (`run`, `let`, `with`, ...) for each
    /// call-argument lambda literal that carries no explicit `label@`.
    pub implicit_lambda_labels: FxHashMap<ExprId<'db>, smol_str::SmolStr>,
    /// The `Call`/`FieldAccess` expressions that are the inner `call` of a
    /// `SafeCall` (`receiver?.member`), each with that `SafeCall`. Inside a
    /// safe call the receiver is non-null when the member runs, but the inner
    /// call node still holds the original nullable receiver, so the
    /// unsafe-call check (K12004) must skip these. Precomputed once from the
    /// body.
    pub safe_call_inner: FxHashMap<ExprId<'db>, ExprId<'db>>,
    /// The set of expressions that are the *receiver* of a `Call`
    /// (`recv.m()` → `recv`). Precomputed once from the body.
    ///
    /// A receiver is the one place a generic call must resolve its own type
    /// parameters standalone: JLS §15.12 makes a method invocation a *poly*
    /// expression only in an assignment or invocation context, so an
    /// invocation in argument position defers its inference variables to the
    /// enclosing call's bound set (§18.5.2), while a qualifier — being
    /// neither context — is a standalone expression whose variables resolve
    /// from its own bounds (§18.4). See `walk::solve::completion_mode`.
    pub call_receivers: FxHashSet<ExprId<'db>>,
    /// The left operand of each assignment: a variable javac attributes as a
    /// variable, not a value, so its type is not captured (ADR-0610). A
    /// Kotlin one is written, not read, so no smart cast applies to it.
    assigned_variables: FxHashSet<ExprId<'db>>,
    /// Every expression that is an argument of a method or constructor
    /// invocation — an invocation context (§5.3), where a generic call joins
    /// the enclosing call's inference instead of resolving alone (§18.5.2).
    /// In Java, each operand of a conditional argument is one too
    /// (`add_conditional_operands`).
    pub call_arguments: FxHashSet<ExprId<'db>>,
    /// Kotlin arguments whose enclosing call has a postponed-atom continuation.
    /// Constructor and anonymous object creation steps do not resume atoms.
    pub kotlin_resumable_arguments: FxHashSet<ExprId<'db>>,
    /// The type of each Java cast whose operand is a call, by that call: the
    /// result a signature-polymorphic invocation takes there (JLS 15.12.3).
    /// It never constrains generic inference through the expected-type stack.
    pub polymorphic_cast_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Kotlin's materialize-like call immediately inside an `as` or `as?`.
    /// The chosen generic signature decides whether the cast may constrain it.
    pub kotlin_cast_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Every result expression of a lambda: its expression body, or the value
    /// of each `return` of its block body that no lambda inside encloses. Its
    /// target is the function type's result (JLS 15.27.3), so a generic call
    /// there joins the inference that gives the lambda its type (JLS 18.2.1).
    pub lambda_results: FxHashSet<ExprId<'db>>,
    /// Every result of a Kotlin branching expression: a generic call there
    /// takes what it leaves open from the other branches, so what it can't
    /// infer is known once they are joined.
    pub kotlin_branch_results: FxHashSet<ExprId<'db>>,
    /// Branch results whose return type depends on a postponed callback.
    /// Their type cannot close an Elvis bypass before the branch completes.
    pub postponed_branch_results: FxHashSet<ExprId<'db>>,
    /// K17005/K17006: the local `var`s a closure of the body reassigns (a
    /// lambda, a local function, or a member of a class the body declares),
    /// with candidate writes used to decide whether a narrowing survives.
    /// Precomputed once from the body and its classes' member bodies.
    pub captured_mutable_locals: crate::refinements::CapturedLocals<'db>,
    /// Capture relations of lexical ancestors, as supplied by completion.
    pub enclosing_captures:
        FxHashMap<FunctionLoc<'db>, Arc<crate::refinements::CapturedLocals<'db>>>,
    /// Writes resolved in this member override the shared ancestor relation.
    pub enclosing_write_values: FxHashMap<ExprId<'db>, Option<Type<'db>>>,
    /// Lexical results available during member revalidation.
    pub enclosing_overrides: FxHashMap<FunctionLoc<'db>, LexicalEnvironment<'db>>,
    /// The signatures methods are read with in place of those they declare.
    pub changed_signatures: Option<Arc<ChangedSignatures<'db>>>,
    /// With changed signatures, the Kotlin calls that several methods take as
    /// far as inference knows.
    pub undecided_calls: FxHashSet<ExprId<'db>>,
    /// Ephemeral lexical frames of live ancestors of an inner PCLA pass.
    pub live_pcla_ancestors: FxHashMap<FunctionLoc<'db>, Arc<LivePclaFrame<'db>>>,
    /// Whether a lexical ancestor has candidate captures.
    pub enclosing_has_captures: bool,
    /// The values written by Kotlin assignments and updates.
    pub assignment_values: FxHashMap<ExprId<'db>, InferTy<'db>>,
    /// The inference stage determines which lexical ancestor results may be
    /// read without creating a query dependency back into this pass.
    pub stage: InferenceStage,
    /// Constraint storage for calls attributed inside postponed bodies.
    pub pcla: Pcla<'db>,
    /// Deferred Kotlin assignability checks whose actual or expected type
    /// carries a postponed PCLA variable. Replay with all the substitutions
    /// from enclosing completion reports mismatches at the inner statement.
    pub postponed_assignability: FxHashMap<InferVarId, Vec<DeferredAssignability<'db>>>,
    /// Maps a lambda's own scope (`ScopeKind::Lambda`) to the receiver type of the
    /// extension-function-type (`T.() -> R`) parameter it was passed as —
    /// e.g. the `MutableList<E>` receiver of a `buildList { add(x) }`
    /// builder lambda. Populated once per lambda by
    /// `walk::func::bind_lambda_implicit_scope` (from `schedule_lambda` for
    /// inline lambdas and `infer_lambda_deferred` for Phase 2 deferred lambdas)
    /// when the lambda's expected, unified, or written type carries a receiver;
    /// consulted by `walk::receivers::kotlin_this` (`this` / `this@label`),
    /// bare property paths (`walk::resolve::infer_path` via
    /// `walk::extension_property`), and bare calls (`walk::bare_call`),
    /// innermost receiver first, without needing a new HIR field or scope-tree
    /// change: the lambda's expected type — and hence its receiver — is only
    /// known once the surrounding call is inferred, which happens after HIR
    /// lowering, so the binding is recorded here at the inference layer
    /// instead.
    pub lambda_receiver_scopes: FxHashMap<vlie_hir::ScopeIdx<'db>, LambdaReceiver<'db>>,
    /// What `it` names in each Kotlin lambda written without a parameter
    /// list, from the time the walk reaches the lambda: its own implicit
    /// parameter or, when it has none, the one around it.
    pub implicit_its: FxHashMap<ExprId<'db>, Option<ImplicitIt<'db>>>,
    /// What `it` names around the class whose member this body is, as the
    /// body that declares the class records it.
    pub enclosing_it: ImplicitParam<'db>,
    /// Dotted-call candidates captured by the class whose member this body is.
    pub enclosing_it_calls: Box<[CapturedIt<'db>]>,
    /// What `it` names where the body declares each of its classes.
    pub class_implicit_params: FxHashMap<vlie_hir::InnerClass, ClassImplicitParams<'db>>,
    /// The Kotlin calls whose result only the result of their one callback
    /// says anything of.
    pub open_calls: FxHashSet<ExprId<'db>>,
    /// Kotlin `callsInPlace` invocation kinds used to invalidate writes
    /// before entering a lambda that can run more than once.
    pub in_place_lambdas: FxHashMap<ExprId<'db>, vlie_def::InvocationKind>,
    /// The lambda arguments the Kotlin callee runs in place, as
    /// kotlinc's capture analysis treats them: its parameter carries a
    /// `callsInPlace` contract of any kind, or is a function parameter of an
    /// `inline` function that is neither `noinline` nor `crossinline`. A
    /// smart cast in one stays as stable as around the call (K17005).
    pub in_place_closures: FxHashSet<ExprId<'db>>,
    /// Call-argument lambdas whose in-place classification is not yet known.
    pub unclassified_closures: FxHashSet<ExprId<'db>>,
    /// Direct lambda arguments visited inside a Kotlin loop. Their calls
    /// resolve after the lambda bodies, so a non-local jump records the
    /// crossed literals and checks them once the call completes.
    pub loop_lambda_args: FxHashSet<ExprId<'db>>,
    /// The loop lambda arguments whose resolved parameters allow non-local
    /// jumps at the file's language level.
    pub inline_loop_lambdas: FxHashSet<ExprId<'db>>,
    /// Conditional narrowings recorded for Kotlin calls whose callee carries
    /// `returns(true | false | null)` or `returnsNotNull()` contract effects.
    pub call_contract_narrowings: FxHashMap<ExprId<'db>, CallContractNarrowings<'db>>,
    /// The smart-cast facts in force where each Kotlin call with arguments
    /// reads its callee: after its receiver, before its arguments, whose own
    /// casts and writes don't reach the callee.
    pub callee_facts: FxHashMap<ExprId<'db>, crate::refinements::FlowNodeId>,
    /// The implicit receiver that supplied the property each bare name reads,
    /// where a smart cast of a receiver was in force and so may have given the
    /// receiver that property. A condition is analyzed for its facts after the
    /// casts its operands were read under are gone.
    pub property_receivers: FxHashMap<ExprId<'db>, vlie_hir::PropertyReceiver<'db>>,
    /// Argument expressions whose uses contribute to the PCLA constraint
    /// system. The no-information check uses these to distinguish contributing
    /// expressions from postponed arguments of unresolved calls.
    pub postponed_consumed_args: FxHashSet<ExprId<'db>>,
    /// The inference problem of each generic call in argument or lambda-result
    /// position whose target is not yet proper (Java JLS 18.5.2; Kotlin K2
    /// `Partial` and postponed-atom completion, `SPC-0550`, `SPC-0570`).
    /// The enclosing invocation joins its bounds before completing the
    /// candidate.
    ///
    /// A poly or partially completed nested call leaves return-type variables
    /// open until an enclosing call supplies its constraints: in Java the
    /// enclosing check phase joins its variables and re-types the argument
    /// against the solved parameter, and in Kotlin the enclosing overload
    /// selection, phase-1 `UntilFirstLambda`, and `Full` completion join it
    /// and write back its solved type arguments and expression type.
    pub nested_calls: FxHashMap<ExprId<'db>, NestedCall<'db>>,
    /// The uninformed variables of Kotlin nested calls and branch results,
    /// diagnosed after completion.
    pub kotlin_nested_no_information: FxHashMap<ExprId<'db>, Vec<(usize, smol_str::SmolStr)>>,
    /// Resolved kind and adaptation state of Kotlin callable references.
    pub kotlin_callable_refs: FxHashMap<ExprId<'db>, CallableRefMeta>,
    /// Pending Kotlin nested calls and the facts at their argument site.
    pub kotlin_suspended: FxHashMap<ExprId<'db>, crate::refinements::FlowNodeId>,
    /// Result expressions of Kotlin SAM arguments and lambdas with an open nested call.
    pub kotlin_joined_lambda_results: FxHashMap<ExprId<'db>, Vec<Option<ExprId<'db>>>>,
    /// Each Java method reference in argument position that elides its type
    /// arguments and denotes a generic method whose return type names its own
    /// type parameters, by the method it denotes: the enclosing invocation
    /// solves those type parameters with its own (JLS 18.2.1, ADR-0652).
    pub nested_method_refs: FxHashMap<ExprId<'db>, ReferencedMethod<'db>>,
    /// Each method reference's site, computed where the reference is
    /// attributed and read by every rule about it (JLS 15.13.1, ADR-0705).
    pub reference_sites: FxHashMap<ExprId<'db>, ReferenceSite<'db>>,
    /// Whether each Java nested generic invocation whose inference stays
    /// open is compatible with a formal parameter naming no variable of the
    /// candidate under test, by argument, formal and phase (JLS 18.5.1):
    /// overload selection checks an argument against each candidate, and an
    /// inner chain is checked once per distinct formal for the body, as
    /// javac caches a deferred argument's speculative type.
    pub formal_fits: std::cell::RefCell<FxHashMap<(ExprId<'db>, Type<'db>, u8), bool>>,
    /// The function type each Java lambda argument was attributed against in
    /// an invocation's check phase, so that a lambda is attributed once per
    /// function type (JLS 18.5.2.2).
    pub attributed_lambdas: FxHashMap<ExprId<'db>, Type<'db>>,
    /// The overload selection each Java call through a receiver made among
    /// the methods of its name the receiver's type has (JLS 15.12.2.1), with
    /// the receiver's class type it was made through: the call's typing
    /// makes it, and its diagnosis through the same type reads it.
    pub receiver_selections: FxHashMap<ExprId<'db>, ReceiverSelection<'db>>,
    /// The overload selection each Java diamond creation made among its
    /// constructors read as generic methods (JLS 15.9.3), for the argument
    /// types it was made for: the diamond's inference and the creation's
    /// diagnosis both read it.
    pub diamond_selections: FxHashMap<ExprId<'db>, DiamondSelection<'db>>,
    /// Each expression a Java invocation's check phase found to convert to
    /// its target only by an unchecked conversion, with that target, by the
    /// invocation: a poly argument, such as a generic call that is itself
    /// unchecked and so erased, or a standalone argument against its
    /// instantiated formal. The invocation is unchecked as if a standalone
    /// argument were (JLS 15.12.2.6, 18.5.2), whenever its selection is
    /// recorded.
    pub unchecked_checked_args: FxHashMap<ExprId<'db>, Vec<(ExprId<'db>, Type<'db>)>>,
    /// Java invocations whose constraint reduction, incorporation, or callback
    /// argument check required an unchecked conversion (JLS §18.2.2, §15.12.2.6).
    /// Stored on the context so invocations whose selection is recorded after
    /// generic inference (such as receiver calls) carry the flag into
    /// [`Invocation::unchecked_bound`].
    pub unchecked_reduction_invocations: FxHashSet<ExprId<'db>>,
    /// Result expressions of Java lambdas checked as arguments of an enclosing
    /// invocation, mapped to that invocation's `ExprId`. `J09011` on the body
    /// result is suppressed when the enclosing invocation recorded an unchecked
    /// invocation (`J09017`) or propagated its inference context into an
    /// enclosing generic invocation.
    pub invocation_lambda_results: FxHashMap<ExprId<'db>, ExprId<'db>>,
    /// Joined nested Java invocations whose inference contexts propagated into
    /// an enclosing generic invocation without turning unchecked beforehand
    /// (javac `Infer.instantiateMethod` propagation + `Attr.checkMethod`).
    pub propagated_invocations: FxHashSet<ExprId<'db>>,
    /// The Java invocations of a generic method whose own inference checks
    /// their arguments, in full or by leaving its context open for the
    /// invocation they are an argument of; any other invocation's arguments
    /// are checked against the chosen member's formals directly.
    pub inferred_invocations: FxHashSet<ExprId<'db>>,
    /// Whether this inference pass should populate opt-in
    /// `crate::BodyLoweringFacts` alongside [`InferenceResult`]. Defaults to
    /// `false` so batch `vlie check` pays nothing.
    pub record_lowering_facts: bool,
    /// Per-call validated argument parameter types, keyed by the call
    /// expression so retyping via `begin_call` clears stale targets cleanly.
    pub call_arg_targets: FxHashMap<ExprId<'db>, Vec<(ExprId<'db>, Type<'db>)>>,
    /// Selected Kotlin call or constructor member and optional varargs element
    /// type, recorded only when `record_lowering_facts` is `true`.
    pub kotlin_invocations: FxHashMap<ExprId<'db>, KotlinInvocationFact<'db>>,
    /// Signature of a language intrinsic whose typing bypasses overload selection.
    pub intrinsic_signatures: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Validated assignment / return / initializer conversions, recorded only
    /// when `record_lowering_facts` is `true` and the conversion succeeds.
    pub valid_conversions: FxHashMap<ExprId<'db>, ValidConversion<'db>>,
    /// Validated Java binary/unary operator operand promotion or unboxing
    /// targets, recorded only when `record_lowering_facts` is `true` and
    /// `binary_result`/`unary_result` succeeds.
    pub operator_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Validated SAM conversions `(pre_conversion_fn_ty, sam_interface_ty)`,
    /// recorded only when `record_lowering_facts` is `true` and functional/SAM
    /// attribution succeeds.
    pub sam_conversions: FxHashMap<ExprId<'db>, (Type<'db>, Type<'db>)>,
    /// Exact Kotlin callable-reference site metadata `(qualifier, bound, name)`,
    /// recorded only when `record_lowering_facts` is `true`.
    pub kotlin_reference_sites:
        FxHashMap<ExprId<'db>, (Option<Type<'db>>, bool, smol_str::SmolStr)>,
    /// `(declared, narrowed)` type pairs for active Kotlin smart casts,
    /// recorded only when `record_lowering_facts` is `true`.
    pub smart_cast_declared_types: FxHashMap<ExprId<'db>, (Type<'db>, Type<'db>)>,
    /// Count of map/set entries saved or restored during speculative call
    /// suspension trials, used by tests to assert subtree-bounded rollback work.
    #[cfg(any(test, feature = "test-utils"))]
    pub speculative_rollback_entries: usize,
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
