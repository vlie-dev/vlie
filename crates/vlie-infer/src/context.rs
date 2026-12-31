// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod detached;
mod detached_java;

use std::cell::OnceCell;
use std::sync::Arc;

pub use detached::{detached_kotlin_inference, is_subtype_in_scope};
pub use detached_java::{DetachedArgument, detached_java_argument};
use la_arena::ArenaMap;
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_common::Diagnostic;
use vlie_hir::{
    BindingId, BodyWithSourceMap, CapturedIt, ClassImplicitParams, ExprId, FunctionLoc,
    ImplicitParam, InferenceResult, ParameterlessLambda, TypeName, TypeRefSource,
};
use vlie_resolve::FileImportMap;
use vlie_salsa::{Db, FileId, TypeId};
use vlie_types::{InferTy, InferVarId, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

pub(crate) use crate::platform_reading::canonicalize_type_in_view;
use crate::refinements::InferenceFlow;
use crate::table::InferenceTable;
use crate::walk::{ImplicitIt, substitute_solved_infer_vars};

/// Replace every `TypeKind::TypeParam { owner, index }` placeholder in `ty`
/// with `solved[index]`, recursing through each type-carrying kind.
///
/// `on_missing` decides what an index with no entry in `solved` becomes:
/// `Some(t)` substitutes `t`; `None` leaves the placeholder untouched, which
/// is what a partially-applied (or entirely raw) owner needs — an unsupplied
/// parameter there is a real state, not an error. Capture self-placeholders
/// keep their identity (JLS 5.1.10). A nullable occurrence,
/// Kotlin's `T?`, is the nullable form of what replaces `T`. A platform
/// occurrence `T!` substitutes both its bounds: a non-null replacement
/// becomes flexible, while a nullable proper type stays nullable because
/// the bounds coincide. An inference variable retains the platform occurrence.
///
/// The same walk serves method inference, class parameter substitution,
/// partial application, and positional declaration-variable renaming.
pub(crate) fn substitute_owner_type_params<'db>(
    db: &'db dyn Db,
    owner: vlie_salsa::TypeId<'db>,
    ty: Type<'db>,
    solved: &[Type<'db>],
    on_missing: Option<Type<'db>>,
) -> Type<'db> {
    map_owner_type_params(db, owner, ty, &|param, index| match solved
        .get(index as usize)
        .copied()
        .or(on_missing)
    {
        Some(t) if param.nullability(db) == Nullability::Nullable => nullable_type(db, t),
        Some(t)
            if param.nullability(db) == Nullability::Unknown
                && (t.nullability(db) != Nullability::Nullable
                    || matches!(t.kind(db), TypeKind::InferVar { .. })) =>
        {
            t.with_platform_occurrence(db)
        }
        Some(t) => t,
        None => param,
    })
}

/// Alpha-rename every `TypeKind::TypeParam { owner: from_owner, index }` with
/// `index < count` in `ty` to `to_owner`, preserving each occurrence's
/// nullability (`T`, `T?`, `T!`), warning enhancements, and capture
/// self-placeholders.
///
/// `on_missing` decides what an index `>= count` of `from_owner` becomes:
/// `None` leaves the placeholder untouched, and `Some(t)` replaces it with `t`.
pub(crate) fn rename_owner_type_params<'db>(
    db: &'db dyn Db,
    from_owner: vlie_salsa::TypeId<'db>,
    to_owner: vlie_salsa::TypeId<'db>,
    count: usize,
    ty: Type<'db>,
    on_missing: Option<Type<'db>>,
) -> Type<'db> {
    if (from_owner == to_owner || count == 0) && on_missing.is_none() {
        return ty;
    }
    map_owner_type_params(db, from_owner, ty, &|param, index| {
        if usize::from(index) < count {
            Type::new(
                db,
                TypeKind::TypeParam {
                    owner: to_owner,
                    index,
                },
                param.nullability(db),
            )
        } else {
            on_missing.unwrap_or(param)
        }
    })
}

/// Maximum nesting depth traversed while substituting or alpha-renaming an
/// owner's type parameters in [`map_owner_type_params`].
const MAX_TYPE_PARAM_MAP_DEPTH: usize = 64;

fn map_owner_type_params<'db>(
    db: &'db dyn Db,
    owner: vlie_salsa::TypeId<'db>,
    ty: Type<'db>,
    replace: &impl Fn(Type<'db>, u16) -> Type<'db>,
) -> Type<'db> {
    map_owner_type_params_bounded(db, owner, ty, replace, 0)
}

fn map_owner_type_params_bounded<'db>(
    db: &'db dyn Db,
    owner: vlie_salsa::TypeId<'db>,
    ty: Type<'db>,
    replace: &impl Fn(Type<'db>, u16) -> Type<'db>,
    depth: usize,
) -> Type<'db> {
    if !ty.has_type_param(db) {
        return ty;
    }
    if depth >= MAX_TYPE_PARAM_MAP_DEPTH {
        return Type::new_error(db);
    }
    let next_depth = depth + 1;
    let recur = |t: Type<'db>| map_owner_type_params_bounded(db, owner, t, replace, next_depth);
    let warning = ty
        .warning_enhancement(db)
        .map(|ew| vlie_types::WarningEnhancement {
            ty: recur(ew.ty),
            origin: ew.origin,
        });
    let kind = match ty.kind(db) {
        TypeKind::TypeParam { owner: o, index }
            if *o == owner && !ty.is_capture_placeholder_of(db, owner) =>
        {
            let substituted = replace(ty, *index);
            return match warning {
                Some(ew) => substituted.with_warning_enhancement(db, ew.ty, ew.origin),
                None => substituted,
            };
        }
        TypeKind::Applied { base, args, outer } => TypeKind::Applied {
            base: *base,
            args: args
                .iter()
                .map(|a| match a {
                    TypeArg::Invariant(t) => TypeArg::Invariant(recur(*t)),
                    TypeArg::Covariant(t) => TypeArg::Covariant(recur(*t)),
                    TypeArg::Contravariant(t) => TypeArg::Contravariant(recur(*t)),
                    TypeArg::Star => TypeArg::Star,
                })
                .collect(),
            outer: outer.map(recur),
        },
        TypeKind::Array(elem) => TypeKind::Array(recur(*elem)),
        TypeKind::Function {
            receiver,
            params,
            ret,
            suspend,
        } => TypeKind::Function {
            receiver: receiver.map(recur),
            params: params.iter().map(|p| recur(*p)).collect(),
            ret: recur(*ret),
            suspend: *suspend,
        },
        TypeKind::Intersection(parts) => {
            TypeKind::Intersection(parts.iter().map(|p| recur(*p)).collect())
        }
        captured @ TypeKind::Captured { .. } => captured.map_capture_bounds(recur),
        TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
            lower: recur(*lower),
            upper: recur(*upper),
        },
        TypeKind::Alias {
            alias_id,
            expansion,
        } => TypeKind::Alias {
            alias_id: *alias_id,
            expansion: recur(*expansion),
        },
        TypeKind::Error
        | TypeKind::Never
        | TypeKind::Unit
        | TypeKind::Primitive(_)
        | TypeKind::IntegerLiteral(_)
        | TypeKind::TypeParam { .. }
        | TypeKind::InferVar { .. } => {
            return match warning {
                Some(ew) => ty.with_warning_enhancement(db, ew.ty, ew.origin),
                None => ty,
            };
        }
    };
    Type::new_with_warning(db, kind, ty.nullability(db), warning)
}

/// Kotlin's `T?` for the type `T`, as a safe call, a safe cast and a type
/// argument for a nullable type parameter give it. A type with one canonical
/// nullability, such as an error type, a primitive or `void`, has no nullable
/// form. Making a definitely-non-null intersection `T & Any` nullable yields
/// `T?`.
pub(crate) fn nullable_type<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> Type<'db> {
    if let TypeKind::Intersection(parts) = ty.kind(db)
        && let [inner, any] = &**parts
        && any.is_bare(db, vlie_salsa::WellKnownType::KotlinAny)
    {
        return inner.or_null(db);
    }
    ty.or_null(db)
}

/// The declaration of each owner a resolution names, read once per
/// inference.
pub(crate) type MemberKinds<'db> = FxHashMap<vlie_salsa::TypeId<'db>, Arc<vlie_def::TypeDecl>>;

/// The `DefId` of member `member_index` of `tid`, kinded by what the member
/// declares: a call to a constructor is a `Constructor`, and a Kotlin
/// property read as a field is a `Property`, so one symbol has one `DefId`
/// whichever expression reached it. A member the owner doesn't list keeps
/// the kind the expression implies.
pub(crate) fn member_def_id<'db>(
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
pub(crate) struct CallableRefMeta {
    /// `Some(mutable)` for property references, `None` for functions and constructors.
    pub(crate) property_mutable: Option<bool>,
    /// Whether the reference used callable-reference adaptation (omitted
    /// defaults, `vararg` expansion, `Unit` coercion, or `suspend` conversion),
    /// which prevents lifting to a reflective `KFunctionN` / `KPropertyN` type.
    pub(crate) adapted: bool,
    /// Whether the selected extension declaration accepts a nullable receiver
    /// (suppressing `K12011` on a bound nullable receiver such as `s::ext`).
    pub(crate) accepts_nullable_receiver: bool,
}

/// Conditional narrowings implied by a Kotlin call's `returns(...) implies`
/// contract, keyed by the call's `ExprId` on [`InferenceContext`].
#[derive(Default)]
pub(crate) struct CallContractNarrowings<'db> {
    /// Facts implied when the call returns `true` (`returns(true) implies ...`).
    pub(crate) on_true: Vec<(vlie_hir::NarrowTarget<'db>, vlie_hir::Narrowing<'db>)>,
    /// Facts implied when the call returns `false` (`returns(false) implies ...`).
    pub(crate) on_false: Vec<(vlie_hir::NarrowTarget<'db>, vlie_hir::Narrowing<'db>)>,
    /// Facts implied when the call returns `null` (`returns(null) implies ...`).
    pub(crate) on_null: Vec<(vlie_hir::NarrowTarget<'db>, vlie_hir::Narrowing<'db>)>,
    /// Facts implied when the call returns non-null (`returnsNotNull() implies ...`).
    pub(crate) on_not_null: Vec<(vlie_hir::NarrowTarget<'db>, vlie_hir::Narrowing<'db>)>,
}

impl<'db> CallContractNarrowings<'db> {
    pub(crate) fn is_empty(&self) -> bool {
        self.on_true.is_empty()
            && self.on_false.is_empty()
            && self.on_null.is_empty()
            && self.on_not_null.is_empty()
    }
}

/// Deferred lambda waiting for more type info before its body can be inferred.
pub(crate) struct DeferredLambda<'db> {
    pub(crate) expr_id: ExprId<'db>,
    /// Number of times this lambda has been re-visited; capped at 2.
    pub(crate) visit_count: u8,
    /// Smart-cast facts active where the lambda was written, so Phase 2 does
    /// not inherit guards established later in the enclosing body.
    pub(crate) entry: crate::refinements::FlowNodeId,
}

/// A local return's edge, which may have to pass through an active finally.
pub(crate) struct LambdaReturnExit {
    pub(crate) try_depth: usize,
    pub(crate) node: crate::refinements::FlowNodeId,
    pub(crate) through_finally: bool,
}

/// Active local-return accumulator for one lambda or anonymous function body
/// currently on the inference walk stack.
pub(crate) struct LambdaReturnFrame<'db> {
    pub(crate) lambda: ExprId<'db>,
    pub(crate) scope: vlie_hir::ReturnScope,
    /// What is expected of the callable's results.
    pub(crate) target: Expected<'db>,
    /// The invocation bound of this callable, if its parameter has one.
    pub(crate) invocation: Option<vlie_def::InvocationKind>,
    /// Pending graph edges of local returns targeting this callable.
    pub(crate) return_exits: Vec<LambdaReturnExit>,
    /// Each local return's value expression and type (`Unit` for a bare return).
    pub(crate) returns: Vec<(Option<ExprId<'db>>, InferTy<'db>)>,
}

/// The value-producing exit expressions recorded for one Kotlin lambda or
/// anonymous function, owned by that callable via return-frame resolution.
#[derive(Clone, Debug)]
pub(crate) struct LambdaValueExits<'db> {
    /// Expressions carried by explicit `return` / `return@label` statements
    /// targeting this callable.
    pub(crate) returns: Vec<ExprId<'db>>,
    /// Normal-exit tail expressions of this callable's body (excluding
    /// diverging branches and nested lambdas).
    pub(crate) tails: Vec<ExprId<'db>>,
    /// Expected return type recorded on the callable's return frame, used as a
    /// fallback when `lambda_targets` has no resolved entry.
    pub(crate) frame_target: Option<InferTy<'db>>,
}

/// The receiver a Kotlin function literal's body has, and the literal.
#[derive(Copy, Clone, Debug)]
pub(crate) struct LambdaReceiver<'db> {
    /// The function literal.
    pub lambda: vlie_hir::ExprId<'db>,
    /// The receiver's type.
    pub ty: Type<'db>,
}

/// What the context of an expression says of the type it should have.
#[derive(Clone, Debug, Default)]
pub(crate) enum Expected<'db> {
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
    pub(crate) fn of_argument(ty: Option<InferTy<'db>>) -> Self {
        ty.map_or(Self::Unknown, Self::Type)
    }

    /// The complete type expected, if one is known.
    pub(crate) fn ty(&self) -> Option<&InferTy<'db>> {
        match self {
            Self::Inferred(ty) | Self::Type(ty) => Some(ty),
            Self::Nothing | Self::Unknown | Self::CallbackInputs(_) => None,
        }
    }
}

/// Input types on which potentially applicable extension overloads agree, without a
/// result target. Shared by the call scheduler and the lambda's walk step.
#[derive(Clone, Debug)]
pub(crate) struct CallbackInputs<'db> {
    /// The common receiver.
    pub(crate) receiver: Option<Type<'db>>,
    /// The common value parameters.
    pub(crate) params: Box<[Type<'db>]>,
    /// Whether the shared input shape belongs to a suspending function.
    pub(crate) suspend: bool,
}

impl<'db> From<Option<InferTy<'db>>> for Expected<'db> {
    /// The type a declaration writes, `None` when it writes none.
    fn from(written: Option<InferTy<'db>>) -> Self {
        written.map_or(Self::Nothing, Self::Type)
    }
}

/// What a lambda whose body the walk is typing inline knows of its function
/// type before the body ran, which its step reads once the body is typed.
pub(crate) enum LambdaFrame<'db> {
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
pub(crate) struct Invocation<'db> {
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
    pub(crate) fn is_unchecked(&self) -> bool {
        !self.unchecked_args.is_empty() || self.unchecked_bound
    }
}

/// The stability report of a read of an unstable member property, with the
/// type the read has without its smart cast. A use that takes that type, such
/// as `val s = b.name`, drops the report.
#[derive(Debug)]
pub(crate) struct UnstableSmartcast<'db> {
    pub(crate) declared: Type<'db>,
    pub(crate) report: Diagnostic,
}

/// A lexical environment supplied by an enclosing body's capture validation.
/// This owns the result and the typed capture relation independently of
/// the inference context that produced them.
#[derive(Clone)]
pub(crate) struct LexicalEnvironment<'db> {
    pub(crate) result: Arc<InferenceResult<'db>>,
    pub(crate) captures: Arc<crate::refinements::CapturedLocals<'db>>,
}

/// Lexical facts of a still-attributed body supplied to a local class's
/// private postponed-constraint pass. Unlike `LexicalEnvironment`, these
/// types may refer to open variables in the shared PCLA namespace. This
/// frame is never returned from an inference query.
pub(crate) struct LivePclaFrame<'db> {
    pub(crate) bindings: FxHashMap<BindingId<'db>, Type<'db>>,
    pub(crate) receivers: FxHashMap<vlie_hir::ScopeIdx<'db>, vlie_hir::LambdaReceiverEntry<'db>>,
    pub(crate) class: vlie_hir::InnerClass,
    pub(crate) facts: vlie_hir::Facts<'db>,
    pub(crate) aliases: vlie_hir::ValueAliases<'db>,
    pub(crate) implicit_params: Option<ClassImplicitParams<'db>>,
}

/// The selected getter result of a generic delegate's declared class and
/// the property's written type. Factory inference reduces the former as a
/// subtype of the latter, in the same system as its actual arguments.
pub(crate) struct DelegateConstraint<'db> {
    pub(crate) base: TypeId<'db>,
    pub(crate) getter_result: Type<'db>,
    pub(crate) property_type: Type<'db>,
}

/// A deferred `K17005`/`K17006` stability check for a narrowed local read whose
/// variable has closure writes in the body, settled at [`InferenceContext::fixup`]
/// once [`InferenceContext::in_place_closures`] covers every call in the body.
#[derive(Debug)]
pub(crate) struct PendingLocalSmartcast<'db> {
    /// Original read, even when a value-producing assertion carries the check.
    pub(crate) read_expr: ExprId<'db>,
    /// The body declaring the read's local.
    pub(crate) owner: FunctionLoc<'db>,
    pub(crate) binding: vlie_hir::BindingId<'db>,
    pub(crate) read: crate::refinements::LocalRead<'db>,
    pub(crate) kind: vlie_common::DiagnosticKind,
    pub(crate) declared: Type<'db>,
    pub(crate) narrowed: Type<'db>,
    pub(crate) recorded_smart_cast: bool,
    /// Set when the read's consumer already accepts the declared type, so
    /// `fixup` still removes any `smart_casts` marker if the read is unstable
    /// without emitting `K17005`.
    pub(crate) suppress_diagnostic: bool,
}

/// A narrowed type available only through a stability check. A consumer that
/// fails on the declared type but succeeds on `narrowed` demands the check.
/// One that takes the declared type stays silent
/// (`MemberTypeTestWithoutASmartcast.kt`). An expression that takes its value
/// from several reads, as a branching one does, has a check for each.
#[derive(Debug)]
pub(crate) struct UnstableTypeTest<'db> {
    pub(crate) narrowed: Type<'db>,
    pub(crate) demands: smallvec::SmallVec<[SmartcastDemand<'db>; 1]>,
}

/// The stability check to make when a consumer needs a tested type.
#[derive(Debug)]
pub(crate) enum SmartcastDemand<'db> {
    /// A member property, whose smart cast isn't stable.
    Member(UnstableSmartcast<'db>),
    /// A local that a closure writes. [`InferenceContext::fixup`] tells
    /// whether its smart cast is stable.
    Local(PendingLocalSmartcast<'db>),
}

impl<'db> SmartcastDemand<'db> {
    /// The type the read has without its smart cast.
    pub(crate) fn declared(&self) -> Type<'db> {
        match self {
            Self::Member(cast) => cast.declared,
            Self::Local(local) => local.declared,
        }
    }

    /// The check for an expression that excludes null from the value of the
    /// read.
    pub(crate) fn non_null(
        mut self,
        db: &'db dyn vlie_salsa::Db,
        view: vlie_def::ClassViewKey<'db>,
    ) -> Self {
        match &mut self {
            Self::Member(cast) => {
                cast.declared = crate::kotlin_view::non_null(db, view, cast.declared);
            }
            Self::Local(local) => {
                local.declared = crate::kotlin_view::non_null(db, view, local.declared);
                local.narrowed = crate::kotlin_view::non_null(db, view, local.narrowed);
            }
        }
        self
    }
}

/// In-progress mutable accumulator for the inference walk.
pub(crate) struct InProgressResult<'db> {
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
    pub(crate) fn new() -> Self {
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
    pub(crate) fn require_type_test(&mut self, test: UnstableTypeTest<'db>) {
        self.require_smartcasts(test.demands);
    }

    /// Make the stability checks `demands`. That of a local waits for `fixup`.
    pub(crate) fn require_smartcasts(
        &mut self,
        demands: impl IntoIterator<Item = SmartcastDemand<'db>>,
    ) {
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

    pub(crate) fn record_expr(&mut self, id: ExprId<'db>, ty: InferTy<'db>) {
        self.expr_tys.insert(id, ty);
    }

    /// Record that `id` is the name of the type `tid`, a static type
    /// reference.
    pub(crate) fn record_type_name(&mut self, id: ExprId<'db>, tid: TypeId<'db>) {
        self.type_names.insert(id, TypeName::Type(tid));
    }

    /// The type that `id` is the name of, if it is a static type reference.
    pub(crate) fn type_name(&self, id: ExprId<'db>) -> Option<TypeId<'db>> {
        match self.type_names.get(&id) {
            Some(TypeName::Type(tid)) => Some(*tid),
            _ => None,
        }
    }

    /// Whether `id` is a static type reference: a type's name, not a value.
    pub(crate) fn is_type_name(&self, id: ExprId<'db>) -> bool {
        matches!(self.type_names.get(&id), Some(TypeName::Type(_)))
    }
}

/// Deferred Kotlin assignability check recorded while an expression still
/// carries a postponed PCLA inference variable.
#[derive(Copy, Clone, Debug)]
pub(crate) struct DeferredAssignability<'db> {
    pub(crate) expr: ExprId<'db>,
    pub(crate) actual: Type<'db>,
    pub(crate) expected: Type<'db>,
    pub(crate) kind: DeferredAssignabilityKind<'db>,
}

/// The selected use that owns a postponed assignability diagnostic.
#[derive(Copy, Clone, Debug)]
pub(crate) enum DeferredAssignabilityKind<'db> {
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
pub(crate) struct InferenceContext<'db> {
    pub(crate) db: &'db dyn Db,
    /// The file of the body, whose compilation's view every library
    /// declaration the walk reads comes through (ADR-0571).
    pub(crate) file: FileId,
    /// The view of `file`'s compilation, which every read of a library
    /// class's shape takes (ADR-0620).
    pub(crate) view: vlie_def::ClassViewKey<'db>,
    pub(crate) func: FunctionLoc<'db>,
    /// Keeps the Arc alive so body/scopes remain valid.
    pub(crate) bwsm: Arc<BodyWithSourceMap<'db>>,
    /// The syntax sites of `bwsm`, read on the first [`Self::sites`] call, so
    /// a walk that reports nothing at a site never records them (ADR-0862).
    sites: OnceCell<Arc<vlie_hir::BodySites<'db>>>,
    /// The expressions whose member another expression of the body names,
    /// collected on the first [`Self::is_receiver`] call.
    receivers: OnceCell<FxHashSet<ExprId<'db>>>,
    /// The constants of the body's `case` labels, collected on the first
    /// [`Self::is_case_constant`] call.
    case_constants: OnceCell<FxHashSet<ExprId<'db>>>,
    /// The owners of the type variables rigid in `func`, computed on the
    /// first `walk::resolve::rigid_type_param_owners` call: they depend on
    /// `func` alone, which a context never changes.
    pub(crate) rigid_owners: OnceCell<Arc<FxHashSet<vlie_salsa::TypeId<'db>>>>,
    pub(crate) file_import_map: Arc<FileImportMap<'db>>,
    pub(crate) table: InferenceTable<'db>,
    pub(crate) in_progress: InProgressResult<'db>,
    pub(crate) refinements: InferenceFlow<'db>,
    /// Expected return type of the function being inferred.
    pub(crate) return_ty: InferTy<'db>,
    /// Stack of expected types pushed by bidirectional context (call args, assignments).
    pub(crate) expected_stack: Vec<Expected<'db>>,
    /// What a `return` in the body currently being walked returns to: the
    /// enclosing method's declared return type, or the innermost lambda's.
    /// Separate from `expected_stack` because a Java block hides the expected
    /// type from its statements, and a `return` statement still needs it.
    pub(crate) return_targets: Vec<Option<InferTy<'db>>>,
    /// What a `yield` in the switch-expression arm currently being walked
    /// yields to: the switch expression's own target.
    pub(crate) yield_targets: Vec<Option<InferTy<'db>>>,
    /// Lambdas deferred due to missing param type context.
    pub(crate) deferred_lambdas: Vec<DeferredLambda<'db>>,
    /// The Kotlin calls typed against a known expected type.
    pub(crate) targeted_calls: FxHashSet<ExprId<'db>>,
    /// The return type of each lambda's target function type, as the last
    /// typing of the lambda saw it, for the congruence check after inference.
    pub(crate) lambda_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    /// The owned value-producing exit expressions (explicit targeted returns
    /// and normal-exit tails) recorded for each Kotlin lambda or anonymous
    /// function when its body finishes.
    pub(crate) lambda_value_exits: FxHashMap<ExprId<'db>, LambdaValueExits<'db>>,
    /// Each lambda argument attributed against its generic invocation's
    /// parameter as the invocation's completion instantiated it, with that
    /// invocation: javac checks such a lambda while it infers the
    /// invocation, so what its body gets wrong is reported at the
    /// invocation (`infer.no.conforming.assignment.exists`).
    pub(crate) lambda_inference_sites: FxHashMap<ExprId<'db>, ExprId<'db>>,
    /// The functional interface type each lambda and method reference was
    /// last typed against, for the checks that read its target type itself,
    /// such as whether it is serializable.
    pub(crate) functional_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    /// The lambdas and method references whose target type is serializable,
    /// which the serializable-access check finds and the result carries.
    pub(crate) serializable_functions: FxHashSet<ExprId<'db>>,
    /// See [`vlie_hir::InferenceResult::compound_assign_operator`].
    pub(crate) compound_assign_operators: FxHashMap<ExprId<'db>, vlie_hir::CompoundAssignOperator>,
    /// The result of each Kotlin call whose own type arguments hold a
    /// captured type, before the published type approximates it.
    pub(crate) captured_results: FxHashMap<ExprId<'db>, Type<'db>>,
    /// The places that the conditions of the entries typed so far wrote, by
    /// the `when` whose subject they test.
    pub(crate) condition_writes:
        FxHashMap<ExprId<'db>, FxHashSet<crate::refinements::NarrowTarget<'db>>>,
    /// See [`vlie_hir::InferenceExtras::ruled_out`].
    pub(crate) ruled_out: FxHashMap<ExprId<'db>, Box<[vlie_hir::Narrowing<'db>]>>,
    /// The `when`s of `ruled_out` whose subject is a local that a closure
    /// writes, with the body declaring it and the read that has to be
    /// stable.
    pub(crate) ruled_out_locals: FxHashMap<ExprId<'db>, SmallVec<[RuledOutLocal<'db>; 2]>>,
    /// The function each Kotlin operator calls, see
    /// [`vlie_hir::InferenceResult::operator_resolutions_of`].
    pub(crate) operator_resolutions: FxHashMap<ExprId<'db>, (TypeId<'db>, u32)>,
    /// The property of a Java getter each expression reads, which a write to
    /// the expression takes the setter from.
    pub(crate) java_properties: FxHashMap<ExprId<'db>, crate::walk::JavaProperty<'db>>,
    /// See [`vlie_hir::InferenceResult::calls_java_property`].
    pub(crate) java_property_calls: FxHashSet<ExprId<'db>>,
    /// See [`vlie_hir::InferenceResult::update_setter`].
    pub(crate) update_setters: FxHashMap<ExprId<'db>, (TypeId<'db>, u32)>,
    /// The locals a processor plugin makes final (ADR-0688).
    pub(crate) final_bindings: FxHashSet<vlie_hir::BindingId<'db>>,
    /// The methods a lookup leaves out, while a call is resolved against a
    /// delegate's type: those the delegate doesn't give its class, because
    /// an excluded type declares them, they are `Object`'s, static or not
    /// public (ADR-0688). Empty outside such a lookup.
    pub(crate) hidden_members: FxHashSet<(vlie_salsa::TypeId<'db>, u32)>,
    /// Function and property bodies whose omitted types the Kotlin walk reads.
    /// The context is shared when a reader records a body.
    implicit_returns_read: std::cell::RefCell<FxHashSet<FunctionLoc<'db>>>,
    /// Expressions that read omitted types, with the function or property
    /// body that supplies each. [`crate::walk::record_implicit_return_calls`]
    /// fills it after resolution.
    pub(crate) implicit_return_calls: FxHashMap<ExprId<'db>, vlie_hir::ImplicitReturnRead<'db>>,
    /// The `invoke` operator each Kotlin call of a value reaches. The call
    /// itself resolves to the value its callee names.
    pub(crate) invoked_operators: FxHashMap<ExprId<'db>, (TypeId<'db>, u32)>,
    /// The `provideDelegate`, `getValue` and `setValue` that each delegate
    /// expression's property calls.
    pub(crate) delegate_operators: FxHashMap<ExprId<'db>, Vec<(TypeId<'db>, u32)>>,
    pub(crate) delegate_constraints: FxHashMap<ExprId<'db>, DelegateConstraint<'db>>,
    /// The reads of a Kotlin local that a smart cast applies to.
    pub(crate) smart_cast_reads: FxHashSet<ExprId<'db>>,
    /// See [`vlie_hir::InferenceExtras::smart_casts`]. A read typed again
    /// keeps what its last typing decided.
    pub(crate) smart_casts: FxHashSet<ExprId<'db>>,
    /// See [`vlie_hir::InferenceExtras::value_callees`], each local with the
    /// body that declares it.
    pub(crate) value_callees: FxHashMap<ExprId<'db>, (FunctionLoc<'db>, vlie_hir::BindingId<'db>)>,
    /// Each Java lambda passed as an argument to an invocation that has one
    /// candidate member, whose function type the lambda alone must meet:
    /// javac reports a body that doesn't as that candidate's inapplicability,
    /// at the lambda (`cant.apply.symbol` in its compact form).
    pub(crate) lone_candidate_lambdas: FxHashSet<ExprId<'db>>,
    /// Whether a solve keeps the captures its target holds: set while a poly
    /// argument is re-typed against a candidate's parameter, whose captures
    /// belong to the enclosing invocation still being checked (ADR-0541's
    /// lifetime rule). A type solved so is never recorded as an expression's.
    pub(crate) keep_target_captures: bool,
    /// The smart casts in force where the body declares each class (see
    /// [`vlie_hir::InferenceResult::class_facts`]).
    pub(crate) class_facts: FxHashMap<vlie_hir::InnerClass, vlie_hir::Facts<'db>>,
    /// Value identities that hold when a class is declared.
    pub(crate) class_aliases: FxHashMap<vlie_hir::InnerClass, vlie_hir::ValueAliases<'db>>,
    /// Facts of captured places on entry to an anonymous initializer.
    pub(crate) initializer_entry: Option<vlie_hir::InitializerFlow<'db>>,
    /// Types bound to locals (binding_id → InferTy).
    pub(crate) binding_types: FxHashMap<BindingId<'db>, InferTy<'db>>,
    /// The record component type each nested pattern of a record pattern
    /// matches (see `InferenceResult::record_component_types`).
    pub(crate) record_component_types: FxHashMap<vlie_hir::PatId<'db>, Type<'db>>,
    /// The enclosing method/constructor's declared return expectation, for the
    /// `return`-statement value checks (J20004/J20005). Set once at the start of
    /// the body walk.
    pub(crate) fn_return: ReturnExpectation<'db>,
    /// Number of enclosing lambda bodies currently being walked. A `return`
    /// inside a lambda returns from the lambda, not the method, so the
    /// `fn_return` checks are suppressed while this is non-zero.
    pub(crate) lambda_depth: u32,
    /// One frame per lambda whose body the walk is typing inline, innermost
    /// last, each beside the lambda expression it belongs to.
    pub(crate) lambda_frames: Vec<(ExprId<'db>, LambdaFrame<'db>)>,
    /// Active lambda / anonymous-function local-return frames, innermost last.
    pub(crate) lambda_return_frames: Vec<LambdaReturnFrame<'db>>,
    /// Implicit Kotlin call-site label (`run`, `let`, `with`, ...) for each
    /// call-argument lambda literal that carries no explicit `label@`.
    pub(crate) implicit_lambda_labels: FxHashMap<ExprId<'db>, smol_str::SmolStr>,
    /// The `Call`/`FieldAccess` expressions that are the inner `call` of a
    /// `SafeCall` (`receiver?.member`), each with that `SafeCall`. Inside a
    /// safe call the receiver is non-null when the member runs, but the inner
    /// call node still holds the original nullable receiver, so the
    /// unsafe-call check (K12004) must skip these. Precomputed once from the
    /// body.
    pub(crate) safe_call_inner: FxHashMap<ExprId<'db>, ExprId<'db>>,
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
    pub(crate) call_receivers: FxHashSet<ExprId<'db>>,
    /// The left operand of each assignment: a variable javac attributes as a
    /// variable, not a value, so its type is not captured (ADR-0610). A
    /// Kotlin one is written, not read, so no smart cast applies to it.
    assigned_variables: FxHashSet<ExprId<'db>>,
    /// Every expression that is an argument of a method or constructor
    /// invocation — an invocation context (§5.3), where a generic call joins
    /// the enclosing call's inference instead of resolving alone (§18.5.2).
    /// In Java, each operand of a conditional argument is one too
    /// (`add_conditional_operands`).
    pub(crate) call_arguments: FxHashSet<ExprId<'db>>,
    /// Kotlin arguments whose enclosing call has a postponed-atom continuation.
    /// Constructor and anonymous object creation steps do not resume atoms.
    pub(crate) kotlin_resumable_arguments: FxHashSet<ExprId<'db>>,
    /// The type of each Java cast whose operand is a call, by that call: the
    /// result a signature-polymorphic invocation takes there (JLS 15.12.3).
    /// It never constrains generic inference through the expected-type stack.
    pub(crate) polymorphic_cast_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Kotlin's materialize-like call immediately inside an `as` or `as?`.
    /// The chosen generic signature decides whether the cast may constrain it.
    pub(crate) kotlin_cast_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Every result expression of a lambda: its expression body, or the value
    /// of each `return` of its block body that no lambda inside encloses. Its
    /// target is the function type's result (JLS 15.27.3), so a generic call
    /// there joins the inference that gives the lambda its type (JLS 18.2.1).
    pub(crate) lambda_results: FxHashSet<ExprId<'db>>,
    /// Every result of a Kotlin branching expression: a generic call there
    /// takes what it leaves open from the other branches, so what it can't
    /// infer is known once they are joined.
    pub(crate) kotlin_branch_results: FxHashSet<ExprId<'db>>,
    /// Branch results whose return type depends on a postponed callback.
    /// Their type cannot close an Elvis bypass before the branch completes.
    pub(crate) postponed_branch_results: FxHashSet<ExprId<'db>>,
    /// K17005/K17006: the local `var`s a closure of the body reassigns (a
    /// lambda, a local function, or a member of a class the body declares),
    /// with candidate writes used to decide whether a narrowing survives.
    /// Precomputed once from the body and its classes' member bodies.
    pub(crate) captured_mutable_locals: crate::refinements::CapturedLocals<'db>,
    /// Capture relations of lexical ancestors, as supplied by completion.
    pub(crate) enclosing_captures:
        FxHashMap<FunctionLoc<'db>, Arc<crate::refinements::CapturedLocals<'db>>>,
    /// Writes resolved in this member override the shared ancestor relation.
    pub(crate) enclosing_write_values: FxHashMap<ExprId<'db>, Option<Type<'db>>>,
    /// Lexical results available during member revalidation.
    pub(crate) enclosing_overrides: FxHashMap<FunctionLoc<'db>, LexicalEnvironment<'db>>,
    /// The signatures methods are read with in place of those they declare.
    pub(crate) changed_signatures: Option<Arc<crate::ChangedSignatures<'db>>>,
    /// With changed signatures, the Kotlin calls that several methods take as
    /// far as inference knows.
    pub(crate) undecided_calls: FxHashSet<ExprId<'db>>,
    /// Ephemeral lexical frames of live ancestors of an inner PCLA pass.
    pub(crate) live_pcla_ancestors: FxHashMap<FunctionLoc<'db>, Arc<LivePclaFrame<'db>>>,
    /// Whether a lexical ancestor has candidate captures.
    pub(crate) enclosing_has_captures: bool,
    /// The values written by Kotlin assignments and updates.
    pub(crate) assignment_values: FxHashMap<ExprId<'db>, InferTy<'db>>,
    /// The inference stage determines which lexical ancestor results may be
    /// read without creating a query dependency back into this pass.
    pub(crate) stage: crate::InferenceStage,
    /// Constraint storage for calls attributed inside postponed bodies.
    pub(crate) pcla: crate::walk::Pcla<'db>,
    /// Deferred Kotlin assignability checks whose actual or expected type
    /// carries a postponed PCLA variable. Replay with all the substitutions
    /// from enclosing completion reports mismatches at the inner statement.
    pub(crate) postponed_assignability: FxHashMap<InferVarId, Vec<DeferredAssignability<'db>>>,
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
    pub(crate) lambda_receiver_scopes: FxHashMap<vlie_hir::ScopeIdx<'db>, LambdaReceiver<'db>>,
    /// What `it` names in each Kotlin lambda written without a parameter
    /// list, from the time the walk reaches the lambda: its own implicit
    /// parameter or, when it has none, the one around it.
    pub(crate) implicit_its: FxHashMap<ExprId<'db>, Option<ImplicitIt<'db>>>,
    /// What `it` names around the class whose member this body is, as the
    /// body that declares the class records it.
    pub(crate) enclosing_it: ImplicitParam<'db>,
    /// Dotted-call candidates captured by the class whose member this body is.
    pub(crate) enclosing_it_calls: Box<[CapturedIt<'db>]>,
    /// What `it` names where the body declares each of its classes.
    pub(crate) class_implicit_params: FxHashMap<vlie_hir::InnerClass, ClassImplicitParams<'db>>,
    /// The Kotlin calls whose result only the result of their one callback
    /// says anything of.
    pub(crate) open_calls: FxHashSet<ExprId<'db>>,
    /// Kotlin `callsInPlace` invocation kinds used to invalidate writes
    /// before entering a lambda that can run more than once.
    pub(crate) in_place_lambdas: FxHashMap<ExprId<'db>, vlie_def::InvocationKind>,
    /// The lambda arguments the Kotlin callee runs in place, as
    /// kotlinc's capture analysis treats them: its parameter carries a
    /// `callsInPlace` contract of any kind, or is a function parameter of an
    /// `inline` function that is neither `noinline` nor `crossinline`. A
    /// smart cast in one stays as stable as around the call (K17005).
    pub(crate) in_place_closures: FxHashSet<ExprId<'db>>,
    /// Call-argument lambdas whose in-place classification is not yet known.
    pub(crate) unclassified_closures: FxHashSet<ExprId<'db>>,
    /// Direct lambda arguments visited inside a Kotlin loop. Their calls
    /// resolve after the lambda bodies, so a non-local jump records the
    /// crossed literals and checks them once the call completes.
    pub(crate) loop_lambda_args: FxHashSet<ExprId<'db>>,
    /// The loop lambda arguments whose resolved parameters allow non-local
    /// jumps at the file's language level.
    pub(crate) inline_loop_lambdas: FxHashSet<ExprId<'db>>,
    /// Conditional narrowings recorded for Kotlin calls whose callee carries
    /// `returns(true | false | null)` or `returnsNotNull()` contract effects.
    pub(crate) call_contract_narrowings: FxHashMap<ExprId<'db>, CallContractNarrowings<'db>>,
    /// The smart-cast facts in force where each Kotlin call with arguments
    /// reads its callee: after its receiver, before its arguments, whose own
    /// casts and writes don't reach the callee.
    pub(crate) callee_facts: FxHashMap<ExprId<'db>, crate::refinements::FlowNodeId>,
    /// The implicit receiver that supplied the property each bare name reads,
    /// where a smart cast of a receiver was in force and so may have given the
    /// receiver that property. A condition is analyzed for its facts after the
    /// casts its operands were read under are gone.
    pub(crate) property_receivers: FxHashMap<ExprId<'db>, vlie_hir::PropertyReceiver<'db>>,
    /// Argument expressions whose uses contribute to the PCLA constraint
    /// system. The no-information check uses these to distinguish contributing
    /// expressions from postponed arguments of unresolved calls.
    pub(crate) postponed_consumed_args: FxHashSet<ExprId<'db>>,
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
    pub(crate) nested_calls: FxHashMap<ExprId<'db>, crate::walk::NestedCall<'db>>,
    /// The uninformed variables of Kotlin nested calls and branch results,
    /// diagnosed after completion.
    pub(crate) kotlin_nested_no_information:
        FxHashMap<ExprId<'db>, Vec<(usize, smol_str::SmolStr)>>,
    /// Resolved kind and adaptation state of Kotlin callable references.
    pub(crate) kotlin_callable_refs: FxHashMap<ExprId<'db>, CallableRefMeta>,
    /// Pending Kotlin nested calls and the facts at their argument site.
    pub(crate) kotlin_suspended: FxHashMap<ExprId<'db>, crate::refinements::FlowNodeId>,
    /// Result expressions of Kotlin SAM arguments and lambdas with an open nested call.
    pub(crate) kotlin_joined_lambda_results: FxHashMap<ExprId<'db>, Vec<Option<ExprId<'db>>>>,
    /// Each Java method reference in argument position that elides its type
    /// arguments and denotes a generic method whose return type names its own
    /// type parameters, by the method it denotes: the enclosing invocation
    /// solves those type parameters with its own (JLS 18.2.1, ADR-0652).
    pub(crate) nested_method_refs: FxHashMap<ExprId<'db>, crate::walk::ReferencedMethod<'db>>,
    /// Each method reference's site, computed where the reference is
    /// attributed and read by every rule about it (JLS 15.13.1, ADR-0705).
    pub(crate) reference_sites: FxHashMap<ExprId<'db>, crate::walk::ReferenceSite<'db>>,
    /// Whether each Java nested generic invocation whose inference stays
    /// open is compatible with a formal parameter naming no variable of the
    /// candidate under test, by argument, formal and phase (JLS 18.5.1):
    /// overload selection checks an argument against each candidate, and an
    /// inner chain is checked once per distinct formal for the body, as
    /// javac caches a deferred argument's speculative type.
    pub(crate) formal_fits: std::cell::RefCell<FxHashMap<(ExprId<'db>, Type<'db>, u8), bool>>,
    /// The function type each Java lambda argument was attributed against in
    /// an invocation's check phase, so that a lambda is attributed once per
    /// function type (JLS 18.5.2.2).
    pub(crate) attributed_lambdas: FxHashMap<ExprId<'db>, Type<'db>>,
    /// The overload selection each Java call through a receiver made among
    /// the methods of its name the receiver's type has (JLS 15.12.2.1), with
    /// the receiver's class type it was made through: the call's typing
    /// makes it, and its diagnosis through the same type reads it.
    pub(crate) receiver_selections: FxHashMap<ExprId<'db>, crate::walk::ReceiverSelection<'db>>,
    /// The overload selection each Java diamond creation made among its
    /// constructors read as generic methods (JLS 15.9.3), for the argument
    /// types it was made for: the diamond's inference and the creation's
    /// diagnosis both read it.
    pub(crate) diamond_selections: FxHashMap<ExprId<'db>, crate::walk::DiamondSelection<'db>>,
    /// Each expression a Java invocation's check phase found to convert to
    /// its target only by an unchecked conversion, with that target, by the
    /// invocation: a poly argument, such as a generic call that is itself
    /// unchecked and so erased, or a standalone argument against its
    /// instantiated formal. The invocation is unchecked as if a standalone
    /// argument were (JLS 15.12.2.6, 18.5.2), whenever its selection is
    /// recorded.
    pub(crate) unchecked_checked_args: FxHashMap<ExprId<'db>, Vec<(ExprId<'db>, Type<'db>)>>,
    /// Java invocations whose constraint reduction, incorporation, or callback
    /// argument check required an unchecked conversion (JLS §18.2.2, §15.12.2.6).
    /// Stored on the context so invocations whose selection is recorded after
    /// generic inference (such as receiver calls) carry the flag into
    /// [`Invocation::unchecked_bound`].
    pub(crate) unchecked_reduction_invocations: FxHashSet<ExprId<'db>>,
    /// Result expressions of Java lambdas checked as arguments of an enclosing
    /// invocation, mapped to that invocation's `ExprId`. `J09011` on the body
    /// result is suppressed when the enclosing invocation recorded an unchecked
    /// invocation (`J09017`) or propagated its inference context into an
    /// enclosing generic invocation.
    pub(crate) invocation_lambda_results: FxHashMap<ExprId<'db>, ExprId<'db>>,
    /// Joined nested Java invocations whose inference contexts propagated into
    /// an enclosing generic invocation without turning unchecked beforehand
    /// (javac `Infer.instantiateMethod` propagation + `Attr.checkMethod`).
    pub(crate) propagated_invocations: FxHashSet<ExprId<'db>>,
    /// The Java invocations of a generic method whose own inference checks
    /// their arguments, in full or by leaving its context open for the
    /// invocation they are an argument of; any other invocation's arguments
    /// are checked against the chosen member's formals directly.
    pub(crate) inferred_invocations: FxHashSet<ExprId<'db>>,
    /// Whether this inference pass should populate opt-in
    /// [`crate::BodyLoweringFacts`] alongside [`InferenceResult`]. Defaults to
    /// `false` so batch `vlie check` pays nothing.
    pub(crate) record_lowering_facts: bool,
    /// Per-call validated argument parameter types, keyed by the call
    /// expression so retyping via `begin_call` clears stale targets cleanly.
    pub(crate) call_arg_targets: FxHashMap<ExprId<'db>, Vec<(ExprId<'db>, Type<'db>)>>,
    /// Selected Kotlin call or constructor member and optional varargs element
    /// type, recorded only when `record_lowering_facts` is `true`.
    pub(crate) kotlin_invocations: FxHashMap<ExprId<'db>, KotlinInvocationFact<'db>>,
    /// Signature of a language intrinsic whose typing bypasses overload selection.
    pub(crate) intrinsic_signatures: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Validated assignment / return / initializer conversions, recorded only
    /// when `record_lowering_facts` is `true` and the conversion succeeds.
    pub(crate) valid_conversions: FxHashMap<ExprId<'db>, ValidConversion<'db>>,
    /// Validated Java binary/unary operator operand promotion or unboxing
    /// targets, recorded only when `record_lowering_facts` is `true` and
    /// `binary_result`/`unary_result` succeeds.
    pub(crate) operator_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    /// Validated SAM conversions `(pre_conversion_fn_ty, sam_interface_ty)`,
    /// recorded only when `record_lowering_facts` is `true` and functional/SAM
    /// attribution succeeds.
    pub(crate) sam_conversions: FxHashMap<ExprId<'db>, (Type<'db>, Type<'db>)>,
    /// Exact Kotlin callable-reference site metadata `(qualifier, bound, name)`,
    /// recorded only when `record_lowering_facts` is `true`.
    pub(crate) kotlin_reference_sites:
        FxHashMap<ExprId<'db>, (Option<Type<'db>>, bool, smol_str::SmolStr)>,
    /// `(declared, narrowed)` type pairs for active Kotlin smart casts,
    /// recorded only when `record_lowering_facts` is `true`.
    pub(crate) smart_cast_declared_types: FxHashMap<ExprId<'db>, (Type<'db>, Type<'db>)>,
    /// Count of map/set entries saved or restored during speculative call
    /// suspension trials, used by tests to assert subtree-bounded rollback work.
    #[cfg(test)]
    pub(crate) speculative_rollback_entries: usize,
}

/// Selected Kotlin invocation or constructor fact retained for lowering.
#[derive(Clone)]
pub(crate) struct KotlinInvocationFact<'db> {
    pub(crate) member: (vlie_salsa::TypeId<'db>, u32),
    pub(crate) is_constructor: bool,
    pub(crate) vararg_element: Option<Type<'db>>,
    /// Formals in declaration order when argument mapping did not project them.
    pub(crate) signature_parameters: Option<Box<[Type<'db>]>>,
    /// Result when a convention call is attributed separately from its enclosing expression.
    pub(crate) signature_result: Option<Type<'db>>,
    /// The selected extension receiver type, when there is one.
    pub(crate) extension_receiver: Option<Type<'db>>,
    /// Whether the selected Kotlin function is suspending.
    pub(crate) suspend: bool,
    /// The invocation waits for joint inference to publish its instantiation.
    pub(crate) awaits_completion: bool,
}

/// Validated value-conversion target recorded at an owning assignment/return
/// site.
#[derive(Copy, Clone)]
pub(crate) struct ValidConversion<'db> {
    pub(crate) target: Type<'db>,
    pub(crate) constant_narrowing: bool,
}

/// What the enclosing method/constructor expects of a `return` statement.
#[derive(Clone)]
pub(crate) enum ReturnExpectation<'db> {
    /// A `void` method or a constructor: `return;` is fine, `return e;` is not.
    Void,
    /// A value-returning method: `return;` is missing a value.
    Value(Type<'db>),
    /// Unknown (a lambda, a Kotlin function, or an unresolved signature) — no
    /// return-value diagnostics are produced.
    Unknown,
}

impl<'db> InferenceContext<'db> {
    /// The declaration of `tid` as this body's compilation reads it: a
    /// library class from the copy its classpath gives first (ADR-0571).
    pub(crate) fn type_decl(&self, tid: TypeId<'_>) -> Arc<vlie_def::TypeDecl> {
        vlie_def::type_decl_in(self.db, self.view, tid)
    }

    /// The direct supertypes of `tid` as this body's file reads them.
    pub(crate) fn supertypes_of(&self, tid: TypeId<'db>) -> vlie_def::DirectSupertypes<'db> {
        vlie_resolve::direct_supertypes_in(self.db, self.view, tid)
    }

    /// The rule deciding which interfaces a lambda or method reference of
    /// this body converts to: that of the language the body is written in.
    pub(crate) fn sam_rule(&self) -> crate::subtype_checker::SamRule {
        crate::subtype_checker::SamRule::of(
            self.file_import_map.language,
            &vlie_salsa::resolve_target_versions(self.db, self.file),
        )
    }

    /// Whether the kotlinc that builds this body's file has `change`.
    pub(crate) fn kotlinc_has(&self, change: vlie_common::KotlincChange) -> bool {
        vlie_salsa::resolve_target_versions(self.db, self.file).kotlinc_has(change)
    }

    /// The modifiers of the method at `member_index` of `owner`, read from
    /// the body that declares it for a local or anonymous class, whose
    /// members no class declaration lists. `None` when that member is no
    /// method.
    pub(crate) fn method_modifiers(
        &self,
        owner: TypeId<'db>,
        member_index: u32,
    ) -> Option<vlie_def::Modifiers> {
        match owner.origin(self.db) {
            vlie_salsa::DeclOrigin::Local { .. } | vlie_salsa::DeclOrigin::Anonymous { .. } => {
                match vlie_hir::local_or_anon_members(self.db, owner)?.get(member_index as usize)? {
                    vlie_def::MemberItem::Method(m) => Some(m.modifiers),
                    _ => None,
                }
            }
            _ => self
                .type_decl(owner)
                .member(self.db, member_index)
                .filter(|m| matches!(m.kind, vlie_def::MemberDeclKind::Method { .. }))
                .map(|m| m.modifiers),
        }
    }

    /// Whether a lookup in progress leaves out the member at `index` of
    /// `owner` (see `hidden_members`).
    pub(crate) fn is_hidden(&self, owner: vlie_salsa::TypeId<'db>, index: u32) -> bool {
        !self.hidden_members.is_empty() && self.hidden_members.contains(&(owner, index))
    }

    /// The declarations of `file` as this body's language reads them: a
    /// Kotlin file's JVM projection from a Java body (ADR-0679).
    pub(crate) fn declarations(
        &self,
        file: vlie_salsa::SourceFile,
    ) -> &'db Arc<vlie_def::ItemTree> {
        vlie_def::declarations_in(self.db, self.view, file)
    }

    /// The function the member at `member_index` of the class at `loc` in
    /// `file`, as [`Self::declarations`] lists it, is declared as.
    pub(crate) fn declared_member_function(
        &self,
        file: vlie_salsa::SourceFile,
        loc: &vlie_def::ItemLoc,
        member_index: u32,
    ) -> FunctionLoc<'db> {
        crate::declared_member_function(self.db, self.view, file, loc, member_index)
    }

    /// The omitted return type of the Kotlin function `callee` of `file`, as
    /// a reader through this body's view sees it, without recording the
    /// read: a caller that only might use the type, as the construction of
    /// an overload candidate that may never be chosen, records it with
    /// [`Self::record_implicit_return`] once the type is used.
    pub(crate) fn viewed_implicit_return_type(
        &self,
        file: vlie_salsa::SourceFile,
        callee: FunctionLoc<'db>,
    ) -> Option<vlie_types::Type<'db>> {
        let ty = crate::fn_inferred_return_type(self.db, callee)?;
        Some(crate::as_viewed(self.db, self.view, file, ty))
    }

    /// The omitted return type of the Kotlin function `callee`, as
    /// [`crate::fn_inferred_return_type`] infers it, recorded as read by this
    /// body.
    pub(crate) fn implicit_return_type(
        &self,
        callee: FunctionLoc<'db>,
    ) -> Option<vlie_types::Type<'db>> {
        self.record_implicit_return(callee);
        crate::fn_inferred_return_type(self.db, callee)
    }

    /// Record that this body's types use the omitted return type of the
    /// Kotlin function `callee`. Only a type that determines the body's
    /// types is recorded, because which bodies use which implicit return
    /// types is what decides whether one depends on itself (K10001): a
    /// candidate read and then not chosen adds no dependency.
    pub(crate) fn record_implicit_return(&self, callee: FunctionLoc<'db>) {
        self.implicit_returns_read.borrow_mut().insert(callee);
    }

    /// Whether `accepts` takes a candidate. What it reads of implicit return
    /// types to decide counts as read by this body only when it does.
    pub(crate) fn reads_if(&self, accepts: impl FnOnce() -> bool) -> bool {
        // Collected apart, so a candidate costs what it reads and never what
        // the body has read so far.
        let before = self.implicit_returns_read.take();
        let accepted = accepts();
        self.keep_reads(before, accepted);
        accepted
    }

    /// The candidate `probe` chooses. As [`Self::reads_if`], what it reads
    /// counts only when it chooses one.
    pub(crate) fn chosen<T>(&self, probe: impl FnOnce() -> Option<T>) -> Option<T> {
        let before = self.implicit_returns_read.take();
        let chosen = probe();
        self.keep_reads(before, chosen.is_some());
        chosen
    }

    /// [`Self::chosen`] for an attempt that types the body as it goes.
    pub(crate) fn typed_if_chosen<T>(
        &mut self,
        attempt: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<T> {
        let before = self.implicit_returns_read.take();
        let typed = attempt(self);
        self.keep_reads(before, typed.is_some());
        typed
    }

    /// Restore the reads `before` a candidate, adding its own when it is
    /// `chosen`.
    fn keep_reads(&self, before: FxHashSet<FunctionLoc<'db>>, chosen: bool) {
        let read = self.implicit_returns_read.replace(before);
        if chosen {
            self.implicit_returns_read.borrow_mut().extend(read);
        }
    }

    /// Snapshot the implicit-return reads recorded so far, for test assertions.
    #[cfg(test)]
    pub(crate) fn implicit_returns_read_snapshot(&self) -> FxHashSet<FunctionLoc<'db>> {
        self.implicit_returns_read.borrow().clone()
    }

    /// A context over the body `bwsm`, which
    /// [`vlie_hir::function_body`]`(func)` lowered.
    pub(crate) fn new(
        db: &'db dyn Db,
        func: FunctionLoc<'db>,
        bwsm: Arc<BodyWithSourceMap<'db>>,
        file_import_map: Arc<FileImportMap<'db>>,
    ) -> Self {
        let view = vlie_def::ClassViewKey::of_file(db, func.file(db));
        let mut table = InferenceTable::new(view);
        let return_ty = table.fresh_var();
        let expression_count = bwsm.body.exprs.len();
        let safe_call_inner = bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| match e {
                vlie_hir::Expr::SafeCall { call, .. } => Some((*call, id)),
                _ => None,
            })
            .collect();
        let call_receivers = bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(_, e)| match e {
                vlie_hir::Expr::Call {
                    receiver: Some(r), ..
                } => Some(*r),
                _ => None,
            })
            .collect();
        let assigned_variables = bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(_, e)| match e {
                vlie_hir::Expr::Assign { target, .. } => Some(*target),
                _ => None,
            })
            .flat_map(|target| {
                // An annotated target, `@Suppress("UNUSED_VALUE") x = 1`, is
                // the target and so is the expression it wraps.
                let mut chain = vec![target];
                let mut current = target;
                while let vlie_hir::Expr::Annotated { expr, .. } = &bwsm.body.exprs[current] {
                    chain.push(*expr);
                    current = *expr;
                }
                chain
            })
            .collect();
        let mut call_arguments: FxHashSet<ExprId<'db>> = bwsm
            .body
            .exprs
            .iter()
            .flat_map(|(_, e)| match e {
                vlie_hir::Expr::Call { args, .. }
                | vlie_hir::Expr::New { args, .. }
                | vlie_hir::Expr::NewAnonymous { args, .. } => args.to_vec(),
                _ => Vec::new(),
            })
            .collect();
        let java = file_import_map.language == vlie_common::Language::Java;
        if !java {
            // Kotlin single-index (`a[i]`) and binary convention operators
            // (`a + b`, `a in b`) desugar to calls, so their argument operands
            // enter partial completion alongside `Expr::Call` arguments.
            for (_, expr) in bwsm.body.exprs.iter() {
                if let Some(arg) = crate::walk::convention_argument(expr) {
                    call_arguments.insert(arg);
                }
            }
        }
        let kotlin_resumable_arguments = if java {
            FxHashSet::default()
        } else {
            bwsm.body
                .exprs
                .iter()
                .filter_map(|(_, expr)| match expr {
                    vlie_hir::Expr::Call { args, .. } => Some(args.iter().copied()),
                    _ => None,
                })
                .flatten()
                .collect()
        };
        let mut lambda_results = lambda_result_expressions(&bwsm, !java);
        add_poly_operands(&bwsm.body, !java, &mut call_arguments);
        add_poly_operands(&bwsm.body, !java, &mut lambda_results);
        let kotlin_branch_results = if java {
            FxHashSet::default()
        } else {
            branch_result_expressions(&bwsm.body)
        };
        // Captured-and-reassigned-`var` instability (K17005/K17006) is a
        // Kotlin-only concept (kotlinc's `CAPTURED_VARIABLE` stability
        // reason applies only to a local `var`; Java has no equivalent
        // notion of smart-cast stability). Skip the computation entirely for
        // non-Kotlin bodies so no Kotlin-only diagnostic can surface for
        // them, matching the language gates used throughout `vlie-infer`.
        let is_kotlin = matches!(
            file_import_map.language,
            vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
        );
        let captured_mutable_locals = if is_kotlin {
            crate::refinements::compute_captured_mutated_locals(db, func, &bwsm)
        } else {
            crate::refinements::CapturedLocals::default()
        };
        let mut implicit_lambda_labels = FxHashMap::default();
        if is_kotlin {
            // A local function's name labels its own body.
            for (_, stmt) in bwsm.body.stmts.iter() {
                if let vlie_hir::Stmt::Let {
                    pat,
                    initializer: Some(function),
                    ..
                } = stmt
                    && let vlie_hir::Pat::Bind { binding, .. } = bwsm.body.pats[*pat]
                    && bwsm.source_map.is_kotlin_local_function(binding)
                {
                    let name = bwsm.body.bindings[binding].name.clone();
                    implicit_lambda_labels.insert(*function, name);
                }
            }
            implicit_lambda_labels.extend(
                bwsm.body
                    .call_argument_labels()
                    .map(|(lambda, name)| (lambda, name.clone())),
            );
        }
        InferenceContext {
            db,
            file: func.file(db),
            view,
            func,
            bwsm,
            sites: OnceCell::new(),
            receivers: OnceCell::new(),
            case_constants: OnceCell::new(),
            rigid_owners: OnceCell::new(),
            file_import_map,
            table,
            in_progress: InProgressResult::new(),
            refinements: InferenceFlow::with_skeleton(
                db,
                view,
                vlie_hir::flow::flow_skeleton(db, func),
            ),
            return_ty,
            expected_stack: Vec::new(),
            return_targets: Vec::new(),
            yield_targets: Vec::new(),
            deferred_lambdas: Vec::new(),
            targeted_calls: FxHashSet::default(),
            lambda_targets: FxHashMap::default(),
            lambda_value_exits: FxHashMap::default(),
            lambda_inference_sites: FxHashMap::default(),
            functional_targets: FxHashMap::default(),
            serializable_functions: FxHashSet::default(),
            compound_assign_operators: FxHashMap::default(),
            captured_results: FxHashMap::default(),
            condition_writes: FxHashMap::default(),
            ruled_out: FxHashMap::default(),
            ruled_out_locals: FxHashMap::default(),
            operator_resolutions: FxHashMap::default(),
            java_properties: FxHashMap::default(),
            java_property_calls: FxHashSet::default(),
            update_setters: FxHashMap::default(),
            final_bindings: FxHashSet::default(),
            hidden_members: FxHashSet::default(),
            implicit_returns_read: std::cell::RefCell::default(),
            implicit_return_calls: FxHashMap::default(),
            invoked_operators: FxHashMap::default(),
            delegate_operators: FxHashMap::default(),
            delegate_constraints: FxHashMap::default(),
            smart_cast_reads: FxHashSet::default(),
            smart_casts: FxHashSet::default(),
            value_callees: FxHashMap::default(),
            lone_candidate_lambdas: FxHashSet::default(),
            keep_target_captures: false,
            class_facts: FxHashMap::default(),
            class_aliases: FxHashMap::default(),
            initializer_entry: None,
            binding_types: FxHashMap::default(),
            record_component_types: FxHashMap::default(),
            fn_return: ReturnExpectation::Unknown,
            lambda_depth: 0,
            lambda_frames: Vec::new(),
            lambda_return_frames: Vec::new(),
            implicit_lambda_labels,
            safe_call_inner,
            call_receivers,
            assigned_variables,
            call_arguments,
            kotlin_resumable_arguments,
            polymorphic_cast_targets: FxHashMap::default(),
            kotlin_cast_targets: FxHashMap::default(),
            lambda_results,
            kotlin_branch_results,
            postponed_branch_results: FxHashSet::default(),
            captured_mutable_locals,
            enclosing_captures: FxHashMap::default(),
            enclosing_write_values: FxHashMap::default(),
            enclosing_overrides: FxHashMap::default(),
            changed_signatures: None,
            undecided_calls: FxHashSet::default(),
            live_pcla_ancestors: FxHashMap::default(),
            enclosing_has_captures: false,
            assignment_values: FxHashMap::default(),
            stage: crate::InferenceStage::Types,
            pcla: crate::walk::Pcla::new(view, func, expression_count),
            postponed_assignability: FxHashMap::default(),
            lambda_receiver_scopes: FxHashMap::default(),
            implicit_its: FxHashMap::default(),
            enclosing_it: ImplicitParam::Unknown,
            enclosing_it_calls: Box::new([]),
            class_implicit_params: FxHashMap::default(),
            open_calls: FxHashSet::default(),
            in_place_lambdas: FxHashMap::default(),
            in_place_closures: FxHashSet::default(),
            unclassified_closures: FxHashSet::default(),
            loop_lambda_args: FxHashSet::default(),
            inline_loop_lambdas: FxHashSet::default(),
            call_contract_narrowings: FxHashMap::default(),
            callee_facts: FxHashMap::default(),
            property_receivers: FxHashMap::default(),
            postponed_consumed_args: FxHashSet::default(),
            nested_calls: FxHashMap::default(),
            kotlin_nested_no_information: FxHashMap::default(),
            kotlin_callable_refs: FxHashMap::default(),
            kotlin_suspended: FxHashMap::default(),
            kotlin_joined_lambda_results: FxHashMap::default(),
            nested_method_refs: FxHashMap::default(),
            formal_fits: std::cell::RefCell::default(),
            attributed_lambdas: FxHashMap::default(),
            receiver_selections: FxHashMap::default(),
            diamond_selections: FxHashMap::default(),
            unchecked_checked_args: FxHashMap::default(),
            unchecked_reduction_invocations: FxHashSet::default(),
            invocation_lambda_results: FxHashMap::default(),
            propagated_invocations: FxHashSet::default(),
            inferred_invocations: FxHashSet::default(),
            reference_sites: FxHashMap::default(),
            record_lowering_facts: false,
            call_arg_targets: FxHashMap::default(),
            kotlin_invocations: FxHashMap::default(),
            intrinsic_signatures: FxHashMap::default(),
            valid_conversions: FxHashMap::default(),
            operator_targets: FxHashMap::default(),
            sam_conversions: FxHashMap::default(),
            kotlin_reference_sites: FxHashMap::default(),
            smart_cast_declared_types: FxHashMap::default(),
            #[cfg(test)]
            speculative_rollback_entries: 0,
        }
    }

    /// Whether the check that reports `kind` runs on the body's file, as
    /// `vlie_salsa::check_enabled` decides it from the configuration and
    /// the file's compilation (ADR-0670).
    pub(crate) fn check_enabled(&self, kind: vlie_common::DiagnosticKind) -> bool {
        vlie_salsa::check_enabled(self.db, self.func.file(self.db), kind)
    }

    /// Borrow the file import map.
    pub(crate) fn fim(&self) -> &FileImportMap<'db> {
        &self.file_import_map
    }

    /// Live resolution facts for the body currently being inferred: answers
    /// `switch_is_enhanced` for `self.func` from the selector types already
    /// inferred in lexical order (without re-entering the `inference` Salsa
    /// query), and reads enclosing creating bodies through `inference_cyclic`.
    pub(crate) fn resolution_facts(&self) -> crate::resolution_facts::WalkFacts<'_, 'db> {
        crate::resolution_facts::WalkFacts::new(self)
    }

    /// Evaluate a Java compile-time constant expression under the walk's live
    /// [`Self::resolution_facts`] so pattern bindings introduced after enhanced
    /// switches shadow constant fields of the same name.
    pub(crate) fn constant_value(
        &self,
        expr: ExprId<'db>,
    ) -> Option<vlie_types::constant::Constant> {
        vlie_resolve::constant::constant_value_with(
            self.db,
            self.func,
            &self.bwsm,
            &self.file_import_map,
            expr,
            &self.resolution_facts(),
        )
    }

    /// Whether a Java switch case guard restricts the case under the walk's
    /// live [`Self::resolution_facts`].
    pub(crate) fn is_restricting_guard(&self, guard: Option<ExprId<'db>>) -> bool {
        vlie_resolve::constant::is_restricting_guard_with(
            self.db,
            self.func,
            &self.bwsm,
            &self.file_import_map,
            guard,
            &self.resolution_facts(),
        )
    }

    /// Resolve `expr` to the local binding it references, checking JLS 6.3.2
    /// pattern introductions against the live switches already inferred.
    pub(crate) fn resolve_local(&self, expr: ExprId<'db>) -> Option<BindingId<'db>> {
        match &self.bwsm.body.exprs[expr] {
            vlie_hir::Expr::LocalRef(b) => Some(*b),
            vlie_hir::Expr::Path(p) if p.segments.len() == 1 => {
                let scope = self.bwsm.scopes.scope_of(expr);
                let facts = self.resolution_facts();
                let is_enhanced = |switch| {
                    vlie_resolve::ResolutionFacts::switch_is_enhanced(
                        &facts, self.db, self.func, switch,
                    )
                };
                vlie_resolve::completion::local_named_in_force(
                    self.db,
                    &self.file_import_map,
                    self.func,
                    &self.bwsm,
                    scope,
                    &p.segments[0],
                    &is_enhanced,
                )
            }
            _ => None,
        }
    }

    /// Record the value an assignment stores, as opposed to the assignment
    /// expression's own type. An unresolved value stays in the solver until
    /// fixup. A candidate for which no value is written has no type proof.
    pub(crate) fn record_assignment_value(
        &mut self,
        expr: ExprId<'db>,
        value: Option<InferTy<'db>>,
    ) {
        if !self.captured_mutable_locals.contains_write(self.func, expr)
            && self.func.inner_path(self.db).is_none()
        {
            return;
        }
        let Some(value) = value else {
            self.assignment_values.remove(&expr);
            self.record_capture_value(expr, None);
            return;
        };
        if let Some(ty) = self.table.peek_resolved(&value, self.db)
            && !ty.has_solver_state(self.db)
        {
            self.record_capture_value(expr, Some(ty));
        }
        self.assignment_values.insert(expr, value);
    }

    fn record_capture_value(&mut self, expr: ExprId<'db>, ty: Option<Type<'db>>) {
        self.captured_mutable_locals
            .record_type(self.func, expr, ty);
        if !self.enclosing_captures.is_empty() {
            self.enclosing_write_values.insert(expr, ty);
        }
    }

    /// Read a lexical ancestor in the corresponding inference stage.
    pub(crate) fn enclosing_inference(&self, owner: FunctionLoc<'db>) -> Arc<InferenceResult<'db>> {
        if let Some(environment) = self.enclosing_overrides.get(&owner) {
            return environment.result.clone();
        }
        match self.stage {
            crate::InferenceStage::Types => crate::inference_cyclic(self.db, owner),
            crate::InferenceStage::Complete | crate::InferenceStage::Validate => {
                crate::completed_lexical_ancestor(self.db, owner)
            }
        }
    }

    /// Whether the local's declaring body has candidate capturing writes.
    pub(crate) fn has_capture_candidates(
        &self,
        owner: FunctionLoc<'db>,
        binding: BindingId<'db>,
    ) -> bool {
        if owner == self.func {
            self.captured_mutable_locals.has_captures(binding)
        } else {
            self.enclosing_captures
                .get(&owner)
                .is_some_and(|captures| captures.has_captures(binding))
        }
    }

    /// Check a local or captured read using the same ordered assignment
    /// relation. Only the current body's in-place classification can change.
    pub(crate) fn local_read_unstable(
        &self,
        owner: FunctionLoc<'db>,
        binding: BindingId<'db>,
        read: &crate::refinements::LocalRead<'db>,
        runs_in_place: impl Fn(ExprId<'db>) -> bool,
    ) -> bool {
        if owner == self.func {
            self.captured_mutable_locals
                .is_unstable(binding, self, read, runs_in_place)
        } else {
            self.enclosing_captures
                .get(&owner)
                .is_some_and(|captures| captures.member_read_unstable(self, binding, read))
        }
    }

    /// The InferTy already recorded for `id` by the non-recursive walk, or the
    /// error type if the expression was not (yet) evaluated. A worklist
    /// continuation reads its children's results through this accessor instead of
    /// recursing into them.
    ///
    /// A Java expression whose value javac capture-converts carries the
    /// capture (ADR-0610): see [`Self::captured_value`].
    pub(crate) fn expr_ty(&self, id: ExprId<'db>) -> InferTy<'db> {
        match self.captured_value(id, self.recorded_ty(id)) {
            InferTy::Resolved(ty) => InferTy::Resolved(self.pcla.substitute_fixed(self.db, ty)),
            other => other,
        }
    }

    /// The type recorded for `id` before capture: a cast's is the type it
    /// names, which javac's cast checks compare (`Check.checkRedundantCast`
    /// reads `tree.clazz.type`).
    pub(crate) fn recorded_ty(&self, id: ExprId<'db>) -> InferTy<'db> {
        self.in_progress
            .expr_tys
            .get(id)
            .cloned()
            .unwrap_or_else(|| self.error_ty())
    }

    /// The type of `id` as the receiver of a member access: captured whatever
    /// the expression is, because javac captures a member access's site
    /// (`Attr.visitSelect`, JLS 15.11.1, 15.12.3), so `a[i].get()` on a
    /// `List<?>[]` reads `get` through a capture as `l.get()` does.
    pub(crate) fn receiver_ty(&self, id: ExprId<'db>) -> InferTy<'db> {
        match self.expr_ty(id) {
            InferTy::Resolved(t) if self.captures_java_values() => {
                InferTy::Resolved(crate::walk::capture_at_expression(self, id, t))
            }
            InferTy::Resolved(t) => InferTy::Resolved(self.pcla.receiver_lookup_type(self.db, t)),
            other => other,
        }
    }

    /// The type of `receiver` as seen by a member access: without its null
    /// for a safe selector, which runs only on a value (`receiver?.f()` or
    /// `receiver?.field`).
    pub(crate) fn access_receiver_ty(
        &self,
        access: ExprId<'db>,
        receiver: ExprId<'db>,
    ) -> InferTy<'db> {
        match self.receiver_ty(receiver) {
            InferTy::Resolved(ty)
                if self.safe_call_inner.contains_key(&access)
                    && matches!(
                        ty.nullability(self.db),
                        Nullability::Nullable | Nullability::Unknown
                    )
                    && !matches!(ty.kind(self.db), TypeKind::Error | TypeKind::Never) =>
            {
                InferTy::Resolved(crate::kotlin_view::non_null(self.db, self.view, ty))
            }
            other => other,
        }
    }

    /// `ty`, the type recorded for `id`, as the expression's value: in Java,
    /// the capture of a variable read, an invocation's result, a cast's value
    /// and an assignment's value (JLS 6.5.6.1, 15.12.3, 15.16, 15.26; javac's
    /// `Attr.checkIdInternal`, `visitApply`, `visitTypeCast`, `visitAssign`),
    /// identified by `id` (ADR-0610). The left operand of an assignment is a
    /// variable, not a value, and keeps its declared type. Any other
    /// expression, and a Kotlin one, is its recorded type.
    fn captured_value(&self, id: ExprId<'db>, ty: InferTy<'db>) -> InferTy<'db> {
        let InferTy::Resolved(t) = ty else {
            return ty;
        };
        if !self.captures_java_values()
            || !matches!(
                self.bwsm.body.exprs[id],
                vlie_hir::Expr::LocalRef(_)
                    | vlie_hir::Expr::Path(_)
                    | vlie_hir::Expr::FieldAccess { .. }
                    | vlie_hir::Expr::Call { .. }
                    | vlie_hir::Expr::ForEach { .. }
                    | vlie_hir::Expr::Cast { .. }
                    | vlie_hir::Expr::Assign { .. }
            )
            || self.assigned_variables.contains(&id)
        {
            return InferTy::Resolved(t);
        }
        InferTy::Resolved(crate::walk::capture_at_expression(self, id, t))
    }

    /// Whether `id` is the target of an assignment, the left operand of an
    /// `=`, which writes the variable without reading it.
    pub(crate) fn is_assignment_target(&self, id: ExprId<'db>) -> bool {
        self.assigned_variables.contains(&id)
    }

    /// Whether this body's expression values carry their captures: a Java
    /// body.
    fn captures_java_values(&self) -> bool {
        matches!(self.file_import_map.language, vlie_common::Language::Java)
    }

    /// A [`TypePrinter`] whose display convention matches the file's language,
    /// so Java diagnostics render `int`/`boolean` (not Kotlin's `Int`/`Boolean`).
    pub(crate) fn type_printer(&self) -> crate::TypePrinter<'db> {
        let kotlin = self.file_import_map.language.is_kotlin();
        crate::TypePrinter::new(self.db).with_kotlin_style(kotlin)
    }

    /// The type expected by the enclosing context (top of stack), if any.
    pub(crate) fn current_expected(&self) -> Option<&InferTy<'db>> {
        self.expected().ty()
    }

    /// What the enclosing context (top of stack) expects.
    pub(crate) fn expected(&self) -> &Expected<'db> {
        self.expected_stack.last().unwrap_or(&Expected::Nothing)
    }

    /// Records the class or interface type the lambda or method reference
    /// `expr` is typed against, when the context expects one.
    pub(crate) fn record_functional_target(&mut self, expr: ExprId<'db>) {
        if let Some(InferTy::Resolved(ty)) = self.current_expected().cloned()
            && matches!(ty.kind(self.db), TypeKind::Applied { .. })
        {
            self.functional_targets.insert(expr, ty);
        }
    }

    pub(crate) fn push_expected(&mut self, expected: Expected<'db>) {
        self.expected_stack.push(expected);
    }

    pub(crate) fn pop_expected(&mut self) {
        self.expected_stack.pop();
    }

    /// The target of a `return` in the body being walked, if any.
    pub(crate) fn return_target(&self) -> Option<InferTy<'db>> {
        self.return_targets.last().cloned().flatten()
    }

    pub(crate) fn push_return_target(&mut self, ty: Option<InferTy<'db>>) {
        self.return_targets.push(ty);
    }

    pub(crate) fn pop_return_target(&mut self) {
        self.return_targets.pop();
    }

    /// The target of a `yield` in the switch-expression arm being walked.
    pub(crate) fn yield_target(&self) -> Option<InferTy<'db>> {
        self.yield_targets.last().cloned().flatten()
    }

    pub(crate) fn push_yield_target(&mut self, ty: Option<InferTy<'db>>) {
        self.yield_targets.push(ty);
    }

    pub(crate) fn pop_yield_target(&mut self) {
        self.yield_targets.pop();
    }

    /// The type of a `primitive` value in this body's language: `int` in
    /// Java and `kotlin.Int` in Kotlin.
    pub(crate) fn value_type(&self, primitive: PrimitiveType) -> Type<'db> {
        crate::kotlin_view::value_type(self.db, self.view, primitive)
    }

    /// The type of what yields no value in this body's language: `void` in
    /// Java and `kotlin.Unit` in Kotlin.
    pub(crate) fn unit_type(&self) -> Type<'db> {
        crate::kotlin_view::unit_type(self.db, self.view)
    }

    /// Produce a fresh `Error` type constant.
    pub(crate) fn error_ty(&self) -> InferTy<'db> {
        InferTy::Resolved(Type::new_error(self.db))
    }

    /// Resolve an `ExprId` to its source `TextRange` via the body source map.
    /// Returns `TextRange::default()` when no CST pointer exists (synthetic
    /// or lowering-internal expressions). Several call sites deliberately read
    /// this emptiness as an "is this expression synthetic" signal (e.g.
    /// `is_synthetic_iterator_call`) — do not change this fallback to a
    /// non-empty range, or that detection breaks. Diagnostics about a
    /// synthetic expression must use [`Self::expr_diagnostic_range`] instead.
    pub(crate) fn expr_range(&self, expr: ExprId<'db>) -> rowan::TextRange {
        self.bwsm.source_map.expr_range_in_body(expr)
    }

    /// Whether the source of `outer` holds the source of `inner`. The access
    /// inside a safe call stands where the safe call around it does. Other
    /// lowered invocations stand at their source origin, such as a loop's
    /// iterable. An expression with no source origin belongs to no range.
    pub(crate) fn encloses(&self, outer: ExprId<'db>, inner: ExprId<'db>) -> bool {
        let written = |expr| {
            let expr = self.safe_call_inner.get(&expr).copied().unwrap_or(expr);
            let range = self.expr_range(expr);
            if range.is_empty() {
                self.expr_diagnostic_range(expr)
            } else {
                range
            }
        };
        let inner = written(inner);
        !inner.is_empty() && written(outer).contains_range(inner)
    }

    /// Where `expr` starts within its declaring body, the position a type
    /// it writes is read at, so a local class is in scope there only from
    /// its declaration to the end of its block (JLS 6.3). `None` for a
    /// synthetic expression, which stands nowhere in the source.
    pub(crate) fn expr_position(&self, expr: ExprId<'db>) -> Option<rowan::TextSize> {
        let range = self.expr_range(expr);
        (!range.is_empty()).then_some(range.start())
    }

    /// Where `stmt` starts within its declaring body, as
    /// [`Self::expr_position`] reads an expression's.
    pub(crate) fn stmt_position(&self, stmt: vlie_hir::StmtId<'db>) -> Option<rowan::TextSize> {
        self.bwsm
            .source_map
            .stmt_source(stmt)
            .and_then(Option::as_ref)
            .map(|ptr| ptr.range_in_body())
            .filter(|range| !range.is_empty())
            .map(|range| range.start())
    }

    /// Where `pat` starts within its declaring body, as
    /// [`Self::expr_position`] reads an expression's.
    pub(crate) fn pat_position(&self, pat: vlie_hir::PatId<'db>) -> Option<rowan::TextSize> {
        let range = self.pat_range(pat);
        (!range.is_empty()).then_some(range.start())
    }

    /// The selection of the member a Java call or field access `expr` names:
    /// the `.` before the member's name through the name, where javac reports
    /// a diagnostic about the selected member (ADR-0531), with any explicit
    /// type arguments between them. A name with no `.` before it, as in an
    /// unqualified call, is its own range.
    pub(crate) fn member_selection_range(&self, expr: ExprId<'db>) -> Option<rowan::TextRange> {
        let name = *self.bwsm.source_map.member_name_in_body(&expr)?;
        Some(
            self.java_sites()
                .member_selection_in_body(&expr)
                .copied()
                .unwrap_or(name),
        )
    }

    /// The name the Kotlin call or access `expr` selects, where kotlinc
    /// reports a diagnostic about the selected declaration, or the range of
    /// any other expression.
    pub(crate) fn selected_name_range(&self, expr: ExprId<'db>) -> rowan::TextRange {
        self.bwsm
            .source_map
            .member_name_in_body(&expr)
            .copied()
            .unwrap_or_else(|| self.expr_diagnostic_range(expr))
    }

    /// Where a diagnostic about access to the declaration `expr` uses is
    /// reported: the whole expression in Java and the name it selects in
    /// Kotlin.
    pub(crate) fn access_range(&self, expr: ExprId<'db>) -> rowan::TextRange {
        if self.file_import_map.language.is_kotlin() {
            self.selected_name_range(expr)
        } else {
            self.expr_diagnostic_range(expr)
        }
    }

    /// The syntax sites of the body, recorded on first use by
    /// [`vlie_hir::body_sites`].
    pub(crate) fn sites(&self) -> &Arc<vlie_hir::BodySites<'db>> {
        self.sites
            .get_or_init(|| vlie_hir::body_sites(self.db, self.func))
    }

    /// Whether another expression of the body names a member of `id`, a
    /// field, a method or a method reference, where a type name may stand.
    pub(crate) fn is_receiver(&self, id: ExprId<'db>) -> bool {
        self.receivers
            .get_or_init(|| {
                self.bwsm
                    .body
                    .exprs
                    .iter()
                    .filter_map(|(_, expr)| match expr {
                        vlie_hir::Expr::FieldAccess { receiver, .. } => Some(*receiver),
                        vlie_hir::Expr::Call { receiver, .. }
                        | vlie_hir::Expr::MethodRef { receiver, .. } => *receiver,
                        _ => None,
                    })
                    .collect()
            })
            .contains(&id)
    }

    /// Whether `id` is a constant of a `case` label, which names an enum
    /// constant or stands where a pattern may.
    pub(crate) fn is_case_constant(&self, id: ExprId<'db>) -> bool {
        self.case_constants
            .get_or_init(|| {
                self.bwsm
                    .body
                    .pats
                    .iter()
                    .filter_map(|(_, pat)| match pat {
                        vlie_hir::Pat::Literal(constant) => Some(*constant),
                        _ => None,
                    })
                    .collect()
            })
            .contains(&id)
    }

    /// The Java syntax the body's diagnostics read.
    pub(crate) fn java_sites(&self) -> &vlie_hir::JavaSites<'db> {
        self.sites().java()
    }

    /// The Kotlin syntax the body's name classification reads.
    pub(crate) fn kotlin_sites(&self) -> &vlie_hir::KotlinSites<'db> {
        self.sites().kotlin()
    }

    /// A class instance creation `expr`, `outer.new T(args)` or `new T(args)`,
    /// from its start through its argument list, an anonymous class's body
    /// left out, where javac reports an error about the creation (ADR-0531).
    pub(crate) fn creation_range(&self, expr: ExprId<'db>) -> rowan::TextRange {
        let whole = self.expr_diagnostic_range(expr);
        let end = self
            .java_sites()
            .creation(&expr)
            .and_then(|c| {
                c.arguments_end_in_body()
                    .or_else(|| c.class_type.map(|t| t.range_in_body().end()))
            })
            .filter(|&end| whole.start() <= end)
            .unwrap_or(whole.end());
        rowan::TextRange::new(whole.start(), end)
    }

    /// A Java invocation `call`, from its method's selection, the `.` before
    /// a qualified call's name or an unqualified call's name, through its
    /// argument list, where javac reports an error about applying the method
    /// (ADR-0531); a call with no recorded name, such as a creation, is its
    /// whole expression.
    pub(crate) fn invocation_range(&self, call: ExprId<'db>) -> rowan::TextRange {
        let whole = self.expr_diagnostic_range(call);
        match self.member_selection_range(call) {
            Some(selection) if whole.contains_range(selection) => {
                rowan::TextRange::new(selection.start(), whole.end())
            }
            _ => whole,
        }
    }

    /// The head of the Java class instance creation `creation`, from its
    /// `new` through its argument list, where javac reports an error about
    /// the creation's constructor at the `new` (the `pos` of its tree);
    /// a qualified creation's outer instance and an anonymous class's body
    /// are left out. A creation with no such tokens is its whole expression.
    pub(crate) fn creation_head_range(&self, creation: ExprId<'db>) -> rowan::TextRange {
        self.java_sites()
            .creation(&creation)
            .and_then(|c| {
                let keyword = c.new_keyword_in_body()?;
                let end = c
                    .arguments_end_in_body()
                    .filter(|&end| keyword.start() <= end)
                    .unwrap_or(keyword.end());
                Some(rowan::TextRange::new(keyword.start(), end))
            })
            .unwrap_or_else(|| self.expr_diagnostic_range(creation))
    }

    /// The header of the Java local variable `pat` names, from its first
    /// modifier or its `var` through its name, where javac reports an error
    /// about the declaration at the name (ADR-0531). A name no such
    /// declaration encloses is its own range.
    pub(crate) fn local_header_range(&self, pat: vlie_hir::PatId<'db>) -> rowan::TextRange {
        let name = self.pat_range(pat);
        self.java_sites()
            .local_header_start_in_body(&pat)
            .filter(|&&start| start <= name.end())
            .map_or(name, |&start| rowan::TextRange::new(start, name.end()))
    }

    /// The type the call `call` reads its callee at: `declared` under the
    /// smart casts of `target` in [`Self::callee_facts`].
    pub(crate) fn callee_type(
        &self,
        call: ExprId<'db>,
        target: &crate::refinements::NarrowTarget<'db>,
        declared: Type<'db>,
    ) -> Type<'db> {
        let facts = self
            .callee_facts
            .get(&call)
            .copied()
            .unwrap_or_else(|| self.refinements.top());
        self.refinements
            .narrowed_type_in(facts, target, declared, self.db)
    }

    /// The range to report a diagnostic against `expr` at
    /// ([`vlie_hir::BodySourceMap::expr_diagnostic_range_in_body`]).
    pub(crate) fn expr_diagnostic_range(&self, expr: ExprId<'db>) -> rowan::TextRange {
        self.bwsm
            .source_map
            .expr_diagnostic_range_in_body(&self.bwsm.body, expr)
    }

    /// Resolve a `PatId` to its source `TextRange` via the body source map.
    /// Returns `TextRange::default()` when no CST pointer exists.
    pub(crate) fn pat_range(&self, pat: vlie_hir::PatId<'db>) -> rowan::TextRange {
        self.bwsm.source_map.pat_range_in_body(pat)
    }

    /// Consume the context, run fixup, and produce the final `InferenceResult`
    /// together with opt-in [`crate::BodyLoweringFacts`] when
    /// `record_lowering_facts` is `true`.
    pub(crate) fn fixup_with_lowering_facts(
        mut self,
    ) -> (
        InferenceResult<'db>,
        Option<crate::lowering_facts::BodyLoweringFacts<'db>>,
    ) {
        let db = self.db;
        let view = self.view;
        let kotlin = self.file_import_map.language.is_kotlin();
        let captured_subjects = if kotlin {
            crate::walk::captured_subjects(&self)
        } else {
            Vec::new()
        };
        // A callback may use its enclosing invocation's capture throughout
        // attribution. Project that capture only when publishing the body's
        // types, after the call and its callback have been checked together.
        let published_type = |ty: Type<'db>| publish_type(db, view, kotlin, ty);
        let solved_postponed = crate::walk::complete_body_variables(&self);
        let mut missing_nested: Vec<_> = std::mem::take(&mut self.kotlin_nested_no_information)
            .into_iter()
            .collect();
        missing_nested.sort_by_key(|(expr, _)| expr.into_raw().into_u32());
        for (expr, missing) in missing_nested {
            let solved = self.in_progress.method_type_args.get(&expr);
            for (index, name) in missing {
                let postponed = u8::try_from(index)
                    .ok()
                    .map(|index| self.pcla.variable(expr, u16::from(index)));
                if !postponed.is_some_and(|id| solved_postponed.contains_key(&id))
                    && solved
                        .and_then(|(_, types)| types.get(index))
                        .is_none_or(|ty| {
                            ty.has_error(db)
                                || (self.pcla.committed(expr) && ty.has_solver_state(db))
                        })
                {
                    self.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::with_args(
                            vlie_common::DiagnosticKind::KNoInformationForTypeParameter,
                            self.expr_diagnostic_range(expr),
                            [name],
                        ));
                }
            }
        }
        let mut expr_types: Vec<Option<Type<'db>>> = vec![None; self.bwsm.body.exprs.len()];

        let initializer_flow = self.initializer_flow(&solved_postponed);

        // Resolve all InferTy → Type.
        // Pass None as expected: literals default to Int/Double; expected-type
        // propagation via unification already happened during the walk.
        //
        // The `substitute_solved_infer_vars` pass always runs (not gated on
        // `solved_postponed` being non-empty) — an id that genuinely never
        // got any binding recorded (still needs converting to `Error`, never
        // left as a bare `Postponed` a diagnostic message could print
        // verbatim) is exactly the case `solved_postponed` being empty, or
        // simply not containing that one id, does not cover. The function
        // returns at once for a type without `HAS_INFER_VAR` (ADR-0872),
        // which is almost every expression's.
        for (id, infer_ty) in self.in_progress.expr_tys.iter() {
            let ty = self.table.resolve_completely(infer_ty.clone(), None, db);
            let ty = substitute_solved_infer_vars(db, ty, &solved_postponed);
            let ty = match self.captured_value(id, InferTy::Resolved(ty)) {
                InferTy::Resolved(captured) => captured,
                _ => ty,
            };
            let ty = ground(db, published_type(ty), "an expression type");
            let slot = id.into_raw().into_u32() as usize;
            if slot >= expr_types.len() {
                expr_types.resize(slot + 1, None);
            }
            expr_types[slot] = Some(ty);
        }

        let assignment_value_types = SparseMap::from_entries(
            std::mem::take(&mut self.assignment_values)
                .into_iter()
                .map(|(expr, value)| {
                    let ty = self.table.resolve_completely(value, None, db);
                    let ty = ground(
                        db,
                        published_type(substitute_solved_infer_vars(db, ty, &solved_postponed)),
                        "an assignment value",
                    );
                    self.record_capture_value(expr, Some(ty));
                    (expr, ty)
                })
                .collect(),
        );

        let discarded_lambda_values = self.discarded_lambda_values(&expr_types);
        let sam_rule = self.sam_rule();

        for (when, reads) in std::mem::take(&mut self.ruled_out_locals) {
            if reads.iter().any(|(owner, binding, read)| {
                self.local_read_unstable(*owner, *binding, read, |lambda| {
                    self.in_place_closures.contains(&lambda)
                })
            }) {
                self.ruled_out.remove(&when);
            }
        }

        // Settle K17005/K17006 local smart-cast stability now that
        // `in_place_closures` covers every call in the body (including calls
        // written after the read).
        let mut pending_locals: Vec<(ExprId<'db>, PendingLocalSmartcast<'db>)> =
            std::mem::take(&mut self.in_progress.pending_local_smartcasts)
                .into_iter()
                .collect();
        pending_locals.sort_by_key(|(expr, _)| expr.into_raw().into_u32());
        for (_, mut pending) in pending_locals {
            let expr = pending.read_expr;
            pending.read.narrowed = pending
                .read
                .narrowed
                .map(|ty| substitute_solved_infer_vars(db, ty, &solved_postponed));
            if self.local_read_unstable(pending.owner, pending.binding, &pending.read, |lambda| {
                self.in_place_closures.contains(&lambda)
            }) {
                if pending.recorded_smart_cast {
                    self.smart_casts.remove(&expr);
                }
                if pending.kind == vlie_common::DiagnosticKind::KCapturedVariableSmartcastImpossible
                {
                    // This is the original local read, not the result of an
                    // implicit invocation. An invalidated narrowing cannot
                    // remain the read's published type.
                    let declared = ground(
                        db,
                        published_type(substitute_solved_infer_vars(
                            db,
                            pending.declared,
                            &solved_postponed,
                        )),
                        "an unstable smart-cast declared type",
                    );
                    let slot = expr.into_raw().into_u32() as usize;
                    expr_types[slot] = Some(declared);
                }
                if !pending.suppress_diagnostic {
                    let narrowed =
                        substitute_solved_infer_vars(db, pending.narrowed, &solved_postponed);
                    // Never emit `<error>` into a diagnostic message.
                    if !narrowed.has_error(db) {
                        let display = self.type_printer().display_type(narrowed);
                        let name = if pending.owner == self.func {
                            self.bwsm.body.bindings[pending.binding].name.clone()
                        } else {
                            vlie_hir::function_body(db, pending.owner).body.bindings
                                [pending.binding]
                                .name
                                .clone()
                        };
                        let range = self.expr_diagnostic_range(expr);
                        self.in_progress.diagnostics.push(Diagnostic::with_args(
                            pending.kind,
                            range,
                            [smol_str::SmolStr::new(&display), name],
                        ));
                    }
                }
            }
        }

        // Convert resolution maps into compact sparse tables (ADR-0774).
        use vlie_hir::{
            DefId, DefKind, Expr, ExprTypeMap, InferenceExtras, SolvedTypeArgs, SparseMap,
            SparseSet,
        };

        let mut members = MemberKinds::default();
        let call_resolutions = SparseMap::from_entries(
            self.in_progress
                .call_resolutions
                .iter()
                .filter_map(|(id, resolution)| {
                    resolution.map(|(tid, idx)| {
                        (
                            id,
                            member_def_id(db, self.file, &mut members, tid, idx, DefKind::Function),
                        )
                    })
                })
                .collect(),
        );
        let field_resolutions = SparseMap::from_entries(
            self.in_progress
                .field_resolutions
                .iter()
                .filter_map(|(id, resolution)| {
                    resolution.map(|(tid, idx)| {
                        (
                            id,
                            member_def_id(db, self.file, &mut members, tid, idx, DefKind::Field),
                        )
                    })
                })
                .collect(),
        );
        let method_ref_resolutions = SparseMap::from_entries(
            self.in_progress
                .method_ref_resolutions
                .iter()
                .filter_map(|(id, resolution)| {
                    resolution.map(|(tid, idx)| {
                        (
                            id,
                            member_def_id(db, self.file, &mut members, tid, idx, DefKind::Function),
                        )
                    })
                })
                .collect(),
        );
        let mut operator_resolutions: Vec<_> = self
            .operator_resolutions
            .into_iter()
            .chain(self.invoked_operators)
            .chain(
                self.delegate_operators
                    .into_iter()
                    .flat_map(|(id, functions)| functions.into_iter().map(move |f| (id, f))),
            )
            .map(|(id, (tid, idx))| {
                (
                    id,
                    member_def_id(db, self.file, &mut members, tid, idx, DefKind::Function),
                )
            })
            .collect();
        // Stable, so the functions of one expression keep the order above.
        operator_resolutions.sort_by_key(|(id, _)| id.into_raw());
        let operator_resolutions = operator_resolutions.into_boxed_slice();
        let update_setters = SparseMap::from_entries(
            self.update_setters
                .into_iter()
                .map(|(id, (tid, idx))| {
                    (
                        id,
                        member_def_id(db, self.file, &mut members, tid, idx, DefKind::Function),
                    )
                })
                .collect(),
        );
        let binding_types = SparseMap::from_entries(
            self.binding_types
                .iter()
                .map(|(&b, infer_ty)| {
                    let ty = self.table.resolve_completely(infer_ty.clone(), None, db);
                    let ty = substitute_solved_infer_vars(db, ty, &solved_postponed);
                    (b, ground(db, published_type(ty), "a binding type"))
                })
                .collect(),
        );
        let path_resolutions = SparseMap::from_entries(
            self.in_progress
                .path_resolutions
                .iter()
                .filter_map(|(id, resolved)| {
                    let def_id = match resolved {
                        vlie_resolve::ResolvedName::Local(b) => Some(DefId::new(DefKind::Local {
                            body_owner: self.func,
                            binding: *b,
                        })),
                        vlie_resolve::ResolvedName::Captured { owner, binding } => {
                            Some(DefId::new(DefKind::Local {
                                body_owner: *owner,
                                binding: *binding,
                            }))
                        }
                        vlie_resolve::ResolvedName::Type(tid) => {
                            Some(DefId::new(DefKind::Type(*tid)))
                        }
                        // A bare name that resolves to a field or property of an
                        // enclosing class, or of an implicit extension receiver.
                        // `member_index` is in the owner's space either way.
                        vlie_resolve::ResolvedName::Member {
                            owner,
                            member_index,
                        }
                        | vlie_resolve::ResolvedName::Extension {
                            receiver: owner,
                            member_index,
                        } => Some(member_def_id(
                            db,
                            self.file,
                            &mut members,
                            *owner,
                            *member_index,
                            DefKind::Field,
                        )),
                        // A top-level function is a member of its file's facade
                        // class (SPC-0600).
                        vlie_resolve::ResolvedName::TopLevelFn { file, item_index } => db
                            .lookup_file(*file)
                            .and_then(|sf| vlie_def::source_facade(db, sf))
                            .map(|facade| {
                                member_def_id(
                                    db,
                                    self.file,
                                    &mut members,
                                    facade,
                                    *item_index,
                                    DefKind::Function,
                                )
                            }),
                        _ => None,
                    };
                    def_id.map(|d| (id, d))
                })
                .collect(),
        );

        let constructor_resolutions = SparseMap::from_entries(
            self.in_progress
                .constructor_resolutions
                .iter()
                .map(|(&id, &(tid, idx))| {
                    (
                        id,
                        member_def_id(db, self.file, &mut members, tid, idx, DefKind::Constructor),
                    )
                })
                .collect(),
        );

        let delegated_constructors = SparseMap::from_entries(
            self.in_progress
                .delegated_constructors
                .iter()
                .map(|(&id, &(tid, idx))| {
                    (
                        id,
                        member_def_id(db, self.file, &mut members, tid, idx, DefKind::Constructor),
                    )
                })
                .collect(),
        );

        // J01107: a name in parentheses that resolved to a type, which
        // javac's `Attr.visitParens` rejects, at the parentheses.
        let mut parenthesized_types: Vec<rowan::TextRange> = self
            .bwsm
            .source_map
            .parenthesized_expressions_in_body()
            .filter(|(expr, _)| self.in_progress.is_type_name(**expr))
            .map(|(_, range)| *range)
            .collect();
        parenthesized_types.sort_by_key(|range| range.start());
        self.in_progress
            .diagnostics
            .extend(parenthesized_types.into_iter().map(|range| {
                vlie_common::Diagnostic::new(
                    vlie_common::DiagnosticKind::JIllegalParenthesizedExpression,
                    range,
                )
            }));

        let mut type_ref_resolutions: Vec<_> = self
            .in_progress
            .type_ref_resolutions
            .into_iter()
            .map(|(source, ty)| {
                let ty = published_type(substitute_solved_infer_vars(db, ty, &solved_postponed));
                (source, ground(db, ty, "a type reference"))
            })
            .collect();
        type_ref_resolutions.sort_by_key(|(k, _)| k.sort_key());

        let lambda_receivers: Vec<_> = self
            .lambda_receiver_scopes
            .iter()
            .filter_map(|(scope, literal)| {
                let ty = published_type(substitute_solved_infer_vars(
                    db,
                    literal.ty,
                    &solved_postponed,
                ));
                if ty.has_solver_state(db) {
                    return None;
                }
                let label = match self.bwsm.body.exprs[literal.lambda] {
                    vlie_hir::Expr::Lambda {
                        label: Some(written),
                        ..
                    } => Some(self.bwsm.body.labels[written].name.clone()),
                    _ => self.implicit_lambda_labels.get(&literal.lambda).cloned(),
                };
                Some((*scope, vlie_hir::LambdaReceiverEntry { ty, label }))
            })
            .collect();
        let method_type_args = SparseMap::from_entries(
            self.in_progress
                .method_type_args
                .into_iter()
                .map(|(call, (owner, args))| {
                    let args = args
                        .into_iter()
                        .map(|ty| {
                            let ty = published_type(substitute_solved_infer_vars(
                                db,
                                ty,
                                &solved_postponed,
                            ));
                            ground(db, ty, "a method type argument")
                        })
                        .collect();
                    (call, SolvedTypeArgs { owner, args })
                })
                .collect(),
        );
        let call_candidates = SparseMap::from_entries(
            self.in_progress
                .call_candidates
                .into_iter()
                .filter_map(|(expr, names)| {
                    let mut definitions = Vec::new();
                    for name in names {
                        let member = match name {
                            vlie_resolve::ResolvedName::Member {
                                owner,
                                member_index,
                            }
                            | vlie_resolve::ResolvedName::Extension {
                                receiver: owner,
                                member_index,
                            } => Some((owner, member_index)),
                            vlie_resolve::ResolvedName::TopLevelFn { file, item_index } => db
                                .lookup_file(file)
                                .and_then(|sf| vlie_def::source_facade(db, sf))
                                .map(|facade| (facade, item_index)),
                            _ => None,
                        };
                        if let Some((owner, index)) = member {
                            let def = member_def_id(
                                db,
                                self.file,
                                &mut members,
                                owner,
                                index,
                                DefKind::Function,
                            );
                            if matches!(def.kind, DefKind::Function(_) | DefKind::Constructor(_))
                                && !definitions.contains(&def)
                            {
                                definitions.push(def);
                            }
                        }
                    }
                    (!definitions.is_empty()).then(|| (expr, definitions.into_boxed_slice()))
                })
                .collect(),
        );
        let converted_lambda_params = SparseMap::from_entries(
            self.implicit_its
                .iter()
                .filter_map(|(&lambda, it)| {
                    let it = it.filter(|it| it.lambda == ParameterlessLambda::Own(lambda))?;
                    let ty = it.ty?;
                    let slot = lambda.into_raw().into_u32() as usize;
                    let function = expr_types
                        .get(slot)
                        .copied()
                        .flatten()
                        .is_some_and(|ty| matches!(ty.kind(db), TypeKind::Function { .. }));
                    let ty =
                        published_type(substitute_solved_infer_vars(db, ty, &solved_postponed));
                    (!function).then(|| (lambda, ground(db, ty, "an implicit lambda parameter")))
                })
                .collect(),
        );
        let ground_implicit = |param| match param {
            ImplicitParam::Typed(ty) => {
                let ty = published_type(substitute_solved_infer_vars(db, ty, &solved_postponed));
                if ty.has_solver_state(db) {
                    ImplicitParam::Unknown
                } else {
                    ImplicitParam::Typed(ty)
                }
            }
            undecided => undecided,
        };
        let class_implicit_params = self
            .class_implicit_params
            .into_iter()
            .map(|(class, mut params)| {
                params.read = ground_implicit(params.read);
                for candidate in &mut params.calls {
                    if let CapturedIt::Parameter { param, .. } = candidate {
                        *param = ground_implicit(*param);
                    }
                }
                (class, params)
            })
            .collect();

        let lowering_facts = if self.record_lowering_facts {
            let captured_mutable_locals = self.captured_mutable_locals.entries_for_lowering();
            Some(crate::lowering_facts::extract_lowering_facts(
                crate::lowering_facts::LoweringFactsInput {
                    db,
                    file: self.file,
                    view: self.view,
                    sam_rule,
                    body: &self.bwsm.body,
                    expr_types: &expr_types,
                    solved_postponed: &solved_postponed,
                    members: &mut members,
                    method_type_args: &method_type_args,
                    java_invocations: self.in_progress.invocations,
                    kotlin_invocations: self.kotlin_invocations,
                    intrinsic_signatures: self.intrinsic_signatures,
                    polymorphic_cast_targets: &self.polymorphic_cast_targets,
                    assignment_targets: self.in_progress.assignment_targets,
                    functional_targets: self.functional_targets,
                    lambda_targets: self.lambda_targets,
                    reference_sites: self.reference_sites,
                    raw_method_ref_qualifiers: &self.in_progress.raw_method_ref_qualifiers,
                    kotlin_callable_refs: self.kotlin_callable_refs,
                    kotlin_reference_sites: self.kotlin_reference_sites,
                    lambda_receiver_scopes: &self.lambda_receiver_scopes,
                    implicit_lambda_labels: &self.implicit_lambda_labels,
                    captured_mutable_locals,
                    valid_conversions: self.valid_conversions,
                    call_arg_targets: self.call_arg_targets,
                    operator_targets: self.operator_targets,
                    sam_conversions: self.sam_conversions,
                    smart_casts: &self.smart_casts,
                    smart_cast_declared_types: self.smart_cast_declared_types,
                    contextual_integer_types: &self.in_progress.contextual_integer_types,
                    discarded_lambda_values: &discarded_lambda_values,
                },
            ))
        } else {
            None
        };

        let lambda_outcomes = self.refinements.lambda_outcomes();
        let nonlocal_loop_jumps = self.refinements.into_nonlocal_loop_jumps();
        let ty_of = |expr: ExprId<'db>| {
            expr_types
                .get(expr.into_raw().into_u32() as usize)
                .copied()
                .flatten()
        };
        let null_only_elvis_operands = if kotlin {
            SparseSet::from_keys(
                self.bwsm
                    .body
                    .exprs
                    .iter()
                    .filter_map(|(id, expr)| {
                        let Expr::Elvis { expr: lhs, .. } = expr else {
                            return None;
                        };
                        let null_only = ty_of(*lhs)
                            .is_some_and(|ty| crate::refinements::is_null_only_type(db, ty));
                        let completed_bottom = ty_of(id).is_some_and(|ty| ty.is_nothing(db));
                        (null_only
                            && (completed_bottom
                                || !branch_result_is_postponed(
                                    &self.bwsm.body,
                                    &self.postponed_branch_results,
                                    *lhs,
                                )))
                        .then_some(*lhs)
                    })
                    .collect(),
            )
        } else {
            SparseSet::default()
        };
        let dead_normal_exits = if kotlin {
            SparseSet::from_keys(
                self.bwsm
                    .body
                    .exprs
                    .iter()
                    .filter_map(|(id, expr)| {
                        if !expr.produces_own_value() {
                            return None;
                        }
                        if let Expr::Call { receiver, args, .. } = expr {
                            // A missing receiver cannot establish a Nothing result,
                            // and a non-local loop exit remains a jump to its target.
                            if receiver.is_some_and(|receiver| {
                                ty_of(receiver).is_none_or(|ty| ty.has_error(db))
                            }) || args.iter().any(|&arg| {
                                let mut arg = arg;
                                while let Expr::Annotated { expr, .. } = self.bwsm.body.exprs[arg] {
                                    arg = expr;
                                }
                                nonlocal_loop_jumps
                                    .get(arg)
                                    .is_some_and(|jumps| !jumps.is_empty())
                            }) {
                                return None;
                            }
                        }
                        ty_of(id).is_some_and(|ty| ty.is_nothing(db)).then_some(id)
                    })
                    .collect(),
            )
        } else {
            SparseSet::default()
        };
        let extras = InferenceExtras {
            schema_sources: SparseMap::from_entries(
                self.in_progress.schema_sources.into_iter().collect(),
            ),
            contextual_integer_types: SparseMap::from_entries(
                self.in_progress
                    .contextual_integer_types
                    .into_iter()
                    .collect(),
            ),
            dispatch_receiver_types: SparseMap::from_entries(
                self.in_progress
                    .dispatch_receiver_types
                    .into_iter()
                    .collect(),
            ),
            method_type_args,
            call_candidates,
            method_ref_resolutions,
            constructor_resolutions,
            delegated_constructors,
            type_ref_resolutions: type_ref_resolutions.into_boxed_slice(),
            type_names: SparseMap::from_entries(self.in_progress.type_names.into_iter().collect()),
            self_recursive_calls: SparseSet::from_keys(
                self.in_progress.self_recursive_calls.into_iter().collect(),
            ),
            final_bindings: SparseSet::from_keys(self.final_bindings.into_iter().collect()),
            lambda_invocations: SparseMap::from_entries(
                self.in_place_closures
                    .iter()
                    .map(|&lambda| (lambda, self.in_place_lambdas.get(&lambda).copied()))
                    .collect(),
            ),
            lambda_outcomes: SparseMap::from_entries(lambda_outcomes),
            when_coverage: SparseMap::empty(),
            java_exhaustive_switches: SparseSet::empty(),
            dead_normal_exits,
            null_only_elvis_operands,
            nonlocal_loop_jumps,
            record_component_types: SparseMap::from_entries(
                self.record_component_types
                    .into_iter()
                    .map(|(pat, ty)| {
                        let ty =
                            published_type(substitute_solved_infer_vars(db, ty, &solved_postponed));
                        (pat, ground(db, ty, "a record component type"))
                    })
                    .collect(),
            ),
            anonymous_creation_throws: SparseMap::from_entries(
                self.in_progress
                    .anonymous_creation_throws
                    .into_iter()
                    .collect(),
            ),
            anonymous_supertypes: SparseMap::from_entries(
                self.in_progress
                    .anonymous_supertypes
                    .into_iter()
                    .map(|(at, ty)| {
                        let ty =
                            published_type(substitute_solved_infer_vars(db, ty, &solved_postponed));
                        (at, ground(db, ty, "an anonymous class supertype"))
                    })
                    .collect(),
            ),
            serializable_functions: SparseSet::from_keys(
                self.serializable_functions.into_iter().collect(),
            ),
            smart_casts: SparseSet::from_keys(self.smart_casts.into_iter().collect()),
            value_callees: SparseMap::from_entries(
                self.value_callees
                    .into_iter()
                    .map(|(call, (body_owner, binding))| {
                        let local = DefKind::Local {
                            body_owner,
                            binding,
                        };
                        (call, DefId::new(local))
                    })
                    .collect(),
            ),
            implicit_returns_read: crate::sorted_functions(
                self.implicit_returns_read
                    .into_inner()
                    .into_iter()
                    .collect(),
            ),
            implicit_return_calls: SparseMap::from_entries(
                self.implicit_return_calls.into_iter().collect(),
            ),
            ruled_out: SparseMap::from_entries(self.ruled_out.into_iter().collect()),
            captured_subjects: SparseSet::from_keys(captured_subjects),
            compound_assign_operators: SparseMap::from_entries(
                self.compound_assign_operators.into_iter().collect(),
            ),
            assignment_value_types,
            capture_value_types: self.captured_mutable_locals.value_types(),
            capture_in_place_closures: if self.captured_mutable_locals.is_empty() {
                SparseSet::from_keys(Vec::new())
            } else {
                SparseSet::from_keys(self.in_place_closures.iter().copied().collect())
            },
            has_capture_candidates: !self.captured_mutable_locals.is_empty(),
            operator_resolutions,
            update_setters,
            java_property_calls: SparseSet::from_keys(
                self.java_property_calls.into_iter().collect(),
            ),
            lambda_receivers: SparseMap::from_entries(lambda_receivers),
            discarded_lambda_values: SparseSet::from_keys(discarded_lambda_values),
            converted_lambda_params,
            class_facts: ground_class_facts(db, view, kotlin, self.class_facts, &solved_postponed),
            class_aliases: in_class_order(self.class_aliases.into_iter().collect()),
            class_implicit_params: in_class_order(class_implicit_params),
            initializer_flow,
        };

        let mut diagnostics = self.in_progress.diagnostics;
        let mut unsettled: Vec<(ExprId<'db>, UnstableSmartcast<'db>)> =
            self.in_progress.unstable_smartcasts.into_iter().collect();
        unsettled.sort_by_key(|(read, _)| read.into_raw().into_u32());
        diagnostics.extend(unsettled.into_iter().map(|(_, u)| u.report));

        let result = InferenceResult::new(
            ExprTypeMap::from_slots(expr_types),
            call_resolutions,
            path_resolutions,
            field_resolutions,
            binding_types,
            diagnostics,
            extras,
        );
        let result = if kotlin {
            let coverage =
                crate::flow_match::kotlin_when_coverage(db, self.file, &self.bwsm, &result);
            result.with_match_flow(coverage, Vec::new())
        } else {
            let switches =
                crate::flow_match::expected_exhaustive_switches(db, view, &self.bwsm.body, &result);
            result.with_match_flow(Vec::new(), switches)
        };
        (result, lowering_facts)
    }
}

fn captured_initializer_place(target: &vlie_hir::NarrowTarget<'_>) -> bool {
    use vlie_hir::{NarrowRoot, NarrowTarget};
    match target {
        NarrowTarget::Captured { .. } => true,
        NarrowTarget::Qualified { root, .. } => matches!(&**root, NarrowRoot::Captured { .. }),
        _ => false,
    }
}

impl<'db> InferenceContext<'db> {
    /// Remember the inherited captured environment before an anonymous
    /// initializer executes. The member has its own inference graph.
    pub(crate) fn remember_initializer_entry(&mut self) {
        if !self.func.inner_step(self.db).is_some_and(|step| {
            matches!(step.class, vlie_hir::InnerClass::Anonymous(_))
                && step.member == vlie_hir::InnerMember::ClassInit
        }) {
            return;
        }
        self.initializer_entry = Some(Self::captured_initializer_state(
            self.refinements.facts(),
            self.refinements.value_aliases(),
        ));
    }

    fn captured_initializer_state(
        facts: impl Iterator<Item = (vlie_hir::NarrowTarget<'db>, vlie_hir::Narrowing<'db>)>,
        aliases: vlie_hir::ValueAliases<'db>,
    ) -> vlie_hir::InitializerFlow<'db> {
        let facts = facts
            .filter(|(target, _)| captured_initializer_place(target))
            .collect();
        let aliases = aliases
            .into_vec()
            .into_iter()
            .filter(|(place, representative)| {
                captured_initializer_place(place) && captured_initializer_place(representative)
            })
            .collect();
        vlie_hir::InitializerFlow {
            cleared: Box::default(),
            facts,
            aliases,
        }
    }

    fn initializer_flow(
        &self,
        solved_postponed: &FxHashMap<vlie_types::InferVarId, Type<'db>>,
    ) -> Option<Box<vlie_hir::InitializerFlow<'db>>> {
        let entry = self.initializer_entry.as_ref()?;
        let (facts, aliases) = self
            .refinements
            .normal_exit_facts(self.bwsm.body.body_expr?)?;
        let mut exit = Self::captured_initializer_state(facts.into_vec().into_iter(), aliases);
        let mut cleared: Vec<_> = entry
            .facts
            .iter()
            .filter(|fact| !exit.facts.contains(fact))
            .map(|(target, _)| target.clone())
            .chain(
                entry
                    .aliases
                    .iter()
                    .filter(|alias| !exit.aliases.contains(alias))
                    .map(|(place, _)| place.clone()),
            )
            .collect();
        cleared.sort_by(|a, b| cmp_narrow_target(self.db, a, b));
        cleared.dedup();
        exit.cleared = cleared.into_boxed_slice();
        exit.facts = ground_flow_facts(
            self.db,
            self.view,
            self.file_import_map.language.is_kotlin(),
            exit.facts,
            solved_postponed,
        );
        Some(Box::new(exit))
    }
}

fn publish_type<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    kotlin: bool,
    ty: Type<'db>,
) -> Type<'db> {
    if kotlin && ty.has_transient_capture(db) {
        crate::infer::kotlin::approximate_exit_captures(db, view, ty)
    } else {
        ty
    }
}

/// The facts of `class_facts` a result may hold, in a fixed order: one whose
/// type inference has not decided says nothing outside the body. Both the
/// outer class list and each class's inner facts list are sorted
/// deterministically so `FxHashMap` iteration order never leaks into
/// `InferenceResult::PartialEq`.
fn ground_class_facts<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    kotlin: bool,
    class_facts: FxHashMap<vlie_hir::InnerClass, vlie_hir::Facts<'db>>,
    solved_postponed: &FxHashMap<vlie_types::InferVarId, Type<'db>>,
) -> Box<[(vlie_hir::InnerClass, vlie_hir::Facts<'db>)]> {
    in_class_order(
        class_facts
            .into_iter()
            .map(|(class, facts)| {
                (
                    class,
                    ground_flow_facts(db, view, kotlin, facts, solved_postponed),
                )
            })
            .collect(),
    )
}

fn ground_flow_facts<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    kotlin: bool,
    facts: vlie_hir::Facts<'db>,
    solved_postponed: &FxHashMap<vlie_types::InferVarId, Type<'db>>,
) -> vlie_hir::Facts<'db> {
    use vlie_hir::Narrowing;
    let mut entries: Vec<_> = facts
        .into_vec()
        .into_iter()
        .filter_map(|(target, fact)| {
            let fact = match fact {
                Narrowing::IsType(ty) => {
                    let ty = publish_type(
                        db,
                        view,
                        kotlin,
                        substitute_solved_infer_vars(db, ty, solved_postponed),
                    );
                    if ty.has_solver_state(db) {
                        return None;
                    }
                    Narrowing::IsType(ty)
                }
                Narrowing::IsNotType(ty) => {
                    let ty = publish_type(
                        db,
                        view,
                        kotlin,
                        substitute_solved_infer_vars(db, ty, solved_postponed),
                    );
                    if ty.has_solver_state(db) {
                        return None;
                    }
                    Narrowing::IsNotType(ty)
                }
                Narrowing::NotNull | Narrowing::Null | Narrowing::NotEqualTo(_) => fact,
            };
            let fact_key = narrowing_sort_key(db, &fact);
            Some((fact_key, target, fact))
        })
        .collect();
    entries.sort_by(|a, b| cmp_narrow_target(db, &a.1, &b.1).then_with(|| a.0.cmp(&b.0)));
    entries
        .into_iter()
        .map(|(_, target, fact)| (target, fact))
        .collect()
}

fn cmp_inner_class(a: vlie_salsa::InnerClass, b: vlie_salsa::InnerClass) -> std::cmp::Ordering {
    use vlie_salsa::InnerClass;
    let key = |c| match c {
        InnerClass::Anonymous(index) => (0_u8, index),
        InnerClass::Local(index) => (1_u8, index),
    };
    key(a).cmp(&key(b))
}

fn cmp_inner_member(a: vlie_salsa::InnerMember, b: vlie_salsa::InnerMember) -> std::cmp::Ordering {
    use vlie_salsa::InnerMember;
    let key = |m| match m {
        InnerMember::Method(index) => (0_u8, index, false),
        InnerMember::Field(index) => (1_u8, index, false),
        InnerMember::Initializer(index) => (2_u8, index, false),
        InnerMember::DefaultConstructor => (3_u8, 0, false),
        InnerMember::ClassInit => (4_u8, 0, false),
        InnerMember::Property(index) => (5_u8, index, false),
        InnerMember::Accessor { property, setter } => (6_u8, property, setter),
        InnerMember::Annotations => (7_u8, 0, false),
    };
    key(a).cmp(&key(b))
}

fn cmp_inner_steps(a: &[vlie_salsa::InnerStep], b: &[vlie_salsa::InnerStep]) -> std::cmp::Ordering {
    for (&x, &y) in a.iter().zip(b.iter()) {
        let ord =
            cmp_inner_class(x.class, y.class).then_with(|| cmp_inner_member(x.member, y.member));
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

fn cmp_annotated(a: vlie_salsa::Annotated, b: vlie_salsa::Annotated) -> std::cmp::Ordering {
    use vlie_salsa::Annotated;
    let key = |ann| match ann {
        Annotated::Member(index) => (0_u8, index),
        Annotated::RecordComponents => (1_u8, 0),
        Annotated::Package => (2_u8, 0),
    };
    key(a).cmp(&key(b))
}

fn cmp_body_owner(a: vlie_salsa::BodyOwner, b: vlie_salsa::BodyOwner) -> std::cmp::Ordering {
    use vlie_salsa::BodyOwner;
    let tag = |owner| match owner {
        BodyOwner::Script => 0_u8,
        BodyOwner::Member(_) => 1,
        BodyOwner::DefaultConstructor => 2,
        BodyOwner::Annotations(_) => 3,
        BodyOwner::ClassInit => 4,
        BodyOwner::Accessor { .. } => 5,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (BodyOwner::Member(x), BodyOwner::Member(y)) => x.cmp(&y),
        (BodyOwner::Annotations(x), BodyOwner::Annotations(y)) => cmp_annotated(x, y),
        (
            BodyOwner::Accessor {
                property: p1,
                setter: s1,
            },
            BodyOwner::Accessor {
                property: p2,
                setter: s2,
            },
        ) => p1.cmp(&p2).then_with(|| s1.cmp(&s2)),
        _ => std::cmp::Ordering::Equal,
    })
}

fn cmp_function_loc<'db>(
    db: &'db dyn Db,
    a: FunctionLoc<'db>,
    b: FunctionLoc<'db>,
) -> std::cmp::Ordering {
    if a == b {
        return std::cmp::Ordering::Equal;
    }
    a.file(db)
        .index()
        .cmp(&b.file(db).index())
        .then_with(|| a.item_loc(db).cmp(&b.item_loc(db)))
        .then_with(|| cmp_body_owner(a.owner(db), b.owner(db)))
        .then_with(|| cmp_inner_steps(a.inner(db), b.inner(db)))
}

fn cmp_decl_origin(a: &vlie_salsa::DeclOrigin, b: &vlie_salsa::DeclOrigin) -> std::cmp::Ordering {
    use vlie_salsa::DeclOrigin;
    let tag = |origin: &DeclOrigin| match origin {
        DeclOrigin::Source(_) => 0_u8,
        DeclOrigin::Bytecode => 1,
        DeclOrigin::Anonymous { .. } => 2,
        DeclOrigin::Local { .. } => 3,
        DeclOrigin::MethodTypeParams { .. } => 4,
        DeclOrigin::BytecodeMethodTypeParams { .. } => 5,
        DeclOrigin::InnerMethodTypeParams { .. } => 6,
        DeclOrigin::Schema { .. } => 7,
        DeclOrigin::Error => 8,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (DeclOrigin::Source(f1), DeclOrigin::Source(f2)) => f1.index().cmp(&f2.index()),
        (
            DeclOrigin::Anonymous {
                file: f1,
                top_level: t1,
                nesting: n1,
                owner: o1,
                inner: i1,
                anon_index: a1,
            },
            DeclOrigin::Anonymous {
                file: f2,
                top_level: t2,
                nesting: n2,
                owner: o2,
                inner: i2,
                anon_index: a2,
            },
        ) => f1
            .index()
            .cmp(&f2.index())
            .then_with(|| t1.cmp(t2))
            .then_with(|| n1.as_ref().cmp(n2.as_ref()))
            .then_with(|| cmp_body_owner(*o1, *o2))
            .then_with(|| cmp_inner_steps(i1, i2))
            .then_with(|| a1.cmp(a2)),
        (
            DeclOrigin::Local {
                file: f1,
                top_level: t1,
                nesting: n1,
                owner: o1,
                inner: i1,
                local_index: l1,
            },
            DeclOrigin::Local {
                file: f2,
                top_level: t2,
                nesting: n2,
                owner: o2,
                inner: i2,
                local_index: l2,
            },
        ) => f1
            .index()
            .cmp(&f2.index())
            .then_with(|| t1.cmp(t2))
            .then_with(|| n1.as_ref().cmp(n2.as_ref()))
            .then_with(|| cmp_body_owner(*o1, *o2))
            .then_with(|| cmp_inner_steps(i1, i2))
            .then_with(|| l1.cmp(l2)),
        (
            DeclOrigin::MethodTypeParams {
                file: f1,
                top_level: t1,
                nesting: n1,
                member_index: m1,
            },
            DeclOrigin::MethodTypeParams {
                file: f2,
                top_level: t2,
                nesting: n2,
                member_index: m2,
            },
        ) => f1
            .index()
            .cmp(&f2.index())
            .then_with(|| t1.cmp(t2))
            .then_with(|| n1.as_ref().cmp(n2.as_ref()))
            .then_with(|| m1.cmp(m2)),
        (
            DeclOrigin::BytecodeMethodTypeParams {
                jar_index: j1,
                class_path: c1,
                member_index: m1,
            },
            DeclOrigin::BytecodeMethodTypeParams {
                jar_index: j2,
                class_path: c2,
                member_index: m2,
            },
        ) => j1
            .cmp(j2)
            .then_with(|| c1.as_str().cmp(c2.as_str()))
            .then_with(|| m1.cmp(m2)),
        (
            DeclOrigin::InnerMethodTypeParams {
                class_origin: o1,
                member_index: m1,
            },
            DeclOrigin::InnerMethodTypeParams {
                class_origin: o2,
                member_index: m2,
            },
        ) => cmp_decl_origin(o1, o2).then_with(|| m1.cmp(m2)),
        (
            DeclOrigin::Schema {
                location: l1,
                columns: c1,
            },
            DeclOrigin::Schema {
                location: l2,
                columns: c2,
            },
        ) => l1
            .file
            .index()
            .cmp(&l2.file.index())
            .then_with(|| l1.top_level.cmp(&l2.top_level))
            .then_with(|| l1.nesting.as_ref().cmp(l2.nesting.as_ref()))
            .then_with(|| cmp_body_owner(l1.owner, l2.owner))
            .then_with(|| cmp_inner_steps(&l1.inner, &l2.inner))
            .then_with(|| l1.call.cmp(&l2.call))
            .then_with(|| c1.as_ref().cmp(c2.as_ref())),
        _ => std::cmp::Ordering::Equal,
    })
}

fn cmp_type_id<'db>(db: &'db dyn Db, a: TypeId<'db>, b: TypeId<'db>) -> std::cmp::Ordering {
    if a == b {
        return std::cmp::Ordering::Equal;
    }
    let fa = a.fqn_ref(db);
    let fb = b.fqn_ref(db);
    fa.package
        .as_str()
        .cmp(fb.package.as_str())
        .then_with(|| fa.class_path.as_ref().cmp(fb.class_path.as_ref()))
        .then_with(|| cmp_decl_origin(a.origin_ref(db), b.origin_ref(db)))
}

fn cmp_property_receiver<'db>(
    db: &'db dyn Db,
    a: &vlie_hir::PropertyReceiver<'db>,
    b: &vlie_hir::PropertyReceiver<'db>,
) -> std::cmp::Ordering {
    use vlie_hir::PropertyReceiver;
    let tag = |receiver: &PropertyReceiver<'db>| match receiver {
        PropertyReceiver::Dispatch(_) => 0_u8,
        PropertyReceiver::Classifier(_) => 1,
        PropertyReceiver::Extension(_) => 2,
        PropertyReceiver::Lambda { .. } => 3,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (PropertyReceiver::Dispatch(t1), PropertyReceiver::Dispatch(t2))
        | (PropertyReceiver::Classifier(t1), PropertyReceiver::Classifier(t2)) => {
            cmp_type_id(db, *t1, *t2)
        }
        (PropertyReceiver::Extension(f1), PropertyReceiver::Extension(f2)) => {
            cmp_function_loc(db, *f1, *f2)
        }
        (
            PropertyReceiver::Lambda {
                owner: o1,
                scope: s1,
            },
            PropertyReceiver::Lambda {
                owner: o2,
                scope: s2,
            },
        ) => cmp_function_loc(db, *o1, *o2)
            .then_with(|| s1.into_raw().into_u32().cmp(&s2.into_raw().into_u32())),
        _ => std::cmp::Ordering::Equal,
    })
}

fn cmp_parameterless_lambda<'db>(
    a: ParameterlessLambda<'db>,
    b: ParameterlessLambda<'db>,
) -> std::cmp::Ordering {
    let key = |it| match it {
        ParameterlessLambda::Own(e) => (0_u8, e.into_raw().into_u32()),
        ParameterlessLambda::Enclosing => (1_u8, 0),
    };
    key(a).cmp(&key(b))
}

fn cmp_narrow_root<'db>(
    db: &'db dyn Db,
    a: &vlie_hir::NarrowRoot<'db>,
    b: &vlie_hir::NarrowRoot<'db>,
) -> std::cmp::Ordering {
    use vlie_hir::NarrowRoot;
    let tag = |root: &NarrowRoot<'db>| match root {
        NarrowRoot::Local(_) => 0_u8,
        NarrowRoot::Captured { .. } => 1,
        NarrowRoot::ImplicitIt(_) => 2,
        NarrowRoot::Property { .. } => 3,
        NarrowRoot::Receiver(_) => 4,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (NarrowRoot::Local(b1), NarrowRoot::Local(b2)) => {
            b1.into_raw().into_u32().cmp(&b2.into_raw().into_u32())
        }
        (
            NarrowRoot::Captured {
                owner: o1,
                binding: b1,
            },
            NarrowRoot::Captured {
                owner: o2,
                binding: b2,
            },
        ) => cmp_function_loc(db, *o1, *o2)
            .then_with(|| b1.into_raw().into_u32().cmp(&b2.into_raw().into_u32())),
        (NarrowRoot::ImplicitIt(i1), NarrowRoot::ImplicitIt(i2)) => {
            cmp_parameterless_lambda(*i1, *i2)
        }
        (
            NarrowRoot::Property {
                receiver: r1,
                name: n1,
            },
            NarrowRoot::Property {
                receiver: r2,
                name: n2,
            },
        ) => cmp_property_receiver(db, r1, r2).then_with(|| n1.as_str().cmp(n2.as_str())),
        (NarrowRoot::Receiver(r1), NarrowRoot::Receiver(r2)) => cmp_property_receiver(db, r1, r2),
        _ => std::cmp::Ordering::Equal,
    })
}

pub(crate) fn cmp_narrow_target<'db>(
    db: &'db dyn Db,
    a: &vlie_hir::NarrowTarget<'db>,
    b: &vlie_hir::NarrowTarget<'db>,
) -> std::cmp::Ordering {
    use vlie_hir::NarrowTarget;
    let tag = |target: &NarrowTarget<'db>| match target {
        NarrowTarget::Local(_) => 0_u8,
        NarrowTarget::Captured { .. } => 1,
        NarrowTarget::ImplicitIt(_) => 2,
        NarrowTarget::Property { .. } => 3,
        NarrowTarget::Receiver(_) => 4,
        NarrowTarget::Qualified { .. } => 5,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (NarrowTarget::Local(b1), NarrowTarget::Local(b2)) => {
            b1.into_raw().into_u32().cmp(&b2.into_raw().into_u32())
        }
        (
            NarrowTarget::Captured {
                owner: o1,
                binding: b1,
            },
            NarrowTarget::Captured {
                owner: o2,
                binding: b2,
            },
        ) => cmp_function_loc(db, *o1, *o2)
            .then_with(|| b1.into_raw().into_u32().cmp(&b2.into_raw().into_u32())),
        (NarrowTarget::ImplicitIt(i1), NarrowTarget::ImplicitIt(i2)) => {
            cmp_parameterless_lambda(*i1, *i2)
        }
        (
            NarrowTarget::Property {
                receiver: r1,
                name: n1,
            },
            NarrowTarget::Property {
                receiver: r2,
                name: n2,
            },
        ) => cmp_property_receiver(db, r1, r2).then_with(|| n1.as_str().cmp(n2.as_str())),
        (NarrowTarget::Receiver(r1), NarrowTarget::Receiver(r2)) => {
            cmp_property_receiver(db, r1, r2)
        }
        (
            NarrowTarget::Qualified {
                root: r1,
                segments: s1,
            },
            NarrowTarget::Qualified {
                root: r2,
                segments: s2,
            },
        ) => cmp_narrow_root(db, r1, r2).then_with(|| s1.as_ref().cmp(s2.as_ref())),
        _ => std::cmp::Ordering::Equal,
    })
}

fn narrowing_sort_key<'db>(db: &'db dyn Db, fact: &vlie_hir::Narrowing<'db>) -> String {
    use vlie_hir::Narrowing;
    match fact {
        Narrowing::NotNull => "0".to_string(),
        Narrowing::Null => "1".to_string(),
        Narrowing::NotEqualTo(case) => match case {
            vlie_hir::WhenCase::Boolean(value) => format!("4:bool:{value}"),
            vlie_hir::WhenCase::Null => "4:null".to_string(),
            vlie_hir::WhenCase::Class(class) => {
                format!("4:class:{:?}:{:?}", class.fqn(db), class.origin(db))
            }
            vlie_hir::WhenCase::Enum(member) => format!(
                "4:enum:{:?}:{:?}:{}",
                member.owner.fqn(db),
                member.owner.origin(db),
                member.index
            ),
        },
        Narrowing::IsType(ty) => {
            format!(
                "2:{}",
                crate::infer::constraints::canonical_type_key(db, *ty)
            )
        }
        Narrowing::IsNotType(ty) => {
            format!(
                "3:{}",
                crate::infer::constraints::canonical_type_key(db, *ty)
            )
        }
    }
}

/// The entries of a table of a body's classes in a fixed order.
fn in_class_order<T>(
    mut entries: Vec<(vlie_hir::InnerClass, T)>,
) -> Box<[(vlie_hir::InnerClass, T)]> {
    use vlie_hir::InnerClass;
    entries.sort_by_key(|(class, _)| match class {
        InnerClass::Anonymous(index) => (0, *index),
        InnerClass::Local(index) => (1, *index),
    });
    entries.into_boxed_slice()
}

/// `ty` as it may be stored in an `InferenceResult`: unchanged when it holds
/// no solver state, and `Error` otherwise, so a hover or a message never shows
/// an inference variable or a transient capture (REQ-2401, ADR-0872).
///
/// A debug build panics instead, because an escape is a defect in the walk
/// that let the type through, and the gold suite is where it should surface.
/// `what` names the table, for that message.
pub(crate) fn ground<'db>(db: &'db dyn Db, ty: Type<'db>, what: &str) -> Type<'db> {
    debug_assert!(
        !ty.has_solver_state(db),
        "{what} holds solver state at the fixup boundary: {:?} (SPC-0570 invariant 2)",
        ty.kind(db)
    );
    if !ty.has_solver_state(db) {
        return ty;
    }
    crate::counters::ESCAPED_SOLVER_STATE.incr();
    Type::new_error(db)
}

/// The enclosing type of `tid` when it is an inner class (JLS 8.1.3), as a
/// reference to it names that type.
///
/// A reference that writes a qualifier, `Q.Inner`, passes the type `Q`
/// resolves to as `qualifier`, and the enclosing type is `Q` seen as the
/// class declaring `Inner` (see [`enclosing_type_through`]): `Q` itself, or
/// the supertype a subclass `Q` that inherits `Inner` reaches it through, so
/// `Sub.Inner` with `Sub extends Out<String>` names `Out<String>.Inner`.
///
/// Without a qualifier, `tid` is a simple name resolved from the scope
/// (JLS 6.5.5.1), and a member class so named in `lexical` is the member of
/// the innermost class around it that has the member (JLS 6.4.1, 8.5): the
/// enclosing class itself, whose own type parameters it then takes, or a
/// subclass of it that inherits the member, which takes the arguments that
/// subclass's clauses give the enclosing class, none when one names it raw.
/// So `Mid.In` in the body of `Out<T>` names `Out<T>.Mid.In`. Without a
/// `lexical` class such an enclosing class is raw. A raw enclosing type is
/// always the erased one [`crate::supertypes::erased_enclosing`] gives, and
/// the enclosing type is `None` only when no level of it is generic, so one
/// type written two ways is one interned type.
pub(crate) fn enclosing_type_of<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    tid: vlie_salsa::TypeId<'db>,
    qualifier: Option<Type<'db>>,
    lexical: Option<vlie_salsa::TypeId<'db>>,
) -> Option<Type<'db>> {
    let enclosing = vlie_def::enclosing_instance_class_in(db, view, tid)?;
    if let Some(qualifier) = qualifier {
        return enclosing_type_through(db, view, tid, enclosing, qualifier);
    }
    // When computing `tid`'s own enclosing instance type from inside `tid`
    // (`lexical == Some(tid)`), the enclosing instance is `tid`'s lexically
    // enclosing class `enclosing`, not a superclass instantiation of the same
    // class (`class InverseBidiMap extends AbstractBidiMapTest<V, K>` inside
    // `AbstractBidiMapTest<K, V>`, JLS 8.1.3).
    let scope_start = if lexical == Some(tid) {
        Some(enclosing)
    } else {
        lexical
    };
    let outer = enclosing_type_of(db, view, enclosing, None, scope_start);
    let args = scope_start
        .map(|lexical| enclosing_args_seen_from(db, view, lexical, enclosing))
        .unwrap_or_default();
    if args.is_empty()
        && !vlie_def::type_decl_in(db, view, enclosing)
            .type_params(db)
            .is_empty()
    {
        return crate::supertypes::erased_enclosing(db, view, tid);
    }
    if args.is_empty() && outer.is_none() {
        return None;
    }
    Some(Type::new(
        db,
        TypeKind::Applied {
            base: enclosing,
            args,
            outer,
        },
        Nullability::NotNull,
    ))
}

/// The type `qualifier` has as `enclosing`, the class declaring the inner
/// class a qualified name or a qualified creation reaches through it (JLS
/// 6.5.5.2, 15.9.2): `qualifier` itself when its class is `enclosing`, or
/// the supertype of `qualifier` that is `enclosing`, since the qualifier's
/// class can inherit the member class. The result is the erasure of
/// `inner`'s enclosing type when `qualifier` is raw or reaches `enclosing`
/// through a raw supertype (JLS 4.8), and `None` when it carries no
/// arguments and no enclosing type.
fn enclosing_type_through<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    inner: vlie_salsa::TypeId<'db>,
    enclosing: vlie_salsa::TypeId<'db>,
    qualifier: Type<'db>,
) -> Option<Type<'db>> {
    let TypeKind::Applied { base, args, .. } = qualifier.kind(db) else {
        return None;
    };
    if crate::supertypes::is_raw_class_type(db, view, qualifier) {
        return crate::supertypes::erased_enclosing(db, view, inner);
    }
    let seen = if *base == enclosing {
        qualifier
    } else {
        let seen_as = crate::supertypes::supertype_view(db, view, *base, args, enclosing)?;
        let crate::supertypes::SupertypeView::Args(args) = seen_as else {
            return crate::supertypes::erased_enclosing(db, view, inner);
        };
        // An inner supertype's own enclosing type comes from the clause that
        // names it, which the parameterized supertype chain reads.
        let outer = vlie_def::enclosing_instance_class_in(db, view, enclosing)
            .and_then(|_| {
                crate::supertypes::parameterized_supertypes(db, view, qualifier)
                    .iter()
                    .find(|sup| {
                        matches!(sup.kind(db), TypeKind::Applied { base, .. } if *base == enclosing)
                    })
                    .copied()
            })
            .and_then(|sup| match sup.kind(db) {
                TypeKind::Applied { outer, .. } => *outer,
                _ => None,
            });
        Type::new(
            db,
            TypeKind::Applied {
                base: enclosing,
                args,
                outer,
            },
            Nullability::NotNull,
        )
    };
    match seen.kind(db) {
        TypeKind::Applied { args, outer, .. } if args.is_empty() && outer.is_none() => None,
        _ => Some(seen),
    }
}

/// The qualifier of `type_ref` as a type reference of its own, `Out<String>`
/// for `Out<String>.Inner`, when `type_ref` resolved to `tid` and `tid` is an
/// inner class whose enclosing type that qualifier gives. Each resolver
/// resolves it in its own scope, so the qualifier's head is a simple name
/// from the same scope as the whole reference's.
fn written_qualifier<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    tid: vlie_salsa::TypeId<'db>,
    type_ref: &vlie_def::TypeRef,
) -> Option<vlie_def::TypeRef> {
    vlie_def::enclosing_instance_class_in(db, view, tid)?;
    type_ref.qualifier_type_ref()
}

/// The enclosing type `type_ref`, resolved to the class `tid` in a scope
/// whose innermost class is `lexical`, gives `tid`: the one its written
/// qualifier gives, which `resolve` resolves as a type in that scope, or the
/// one the scope gives the simple name. A qualifier that resolves to no
/// class, as a package does, gives none.
pub(crate) fn enclosing_type_of_ref<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    tid: vlie_salsa::TypeId<'db>,
    type_ref: &vlie_def::TypeRef,
    lexical: Option<vlie_salsa::TypeId<'db>>,
    resolve: &dyn Fn(&vlie_def::TypeRef) -> Type<'db>,
) -> Option<Type<'db>> {
    match written_qualifier(db, view, tid, type_ref) {
        Some(qualifier) => {
            let qualifier = resolve(&qualifier);
            matches!(qualifier.kind(db), TypeKind::Applied { .. })
                .then(|| enclosing_type_of(db, view, tid, Some(qualifier), lexical))
                .flatten()
        }
        None => {
            // JLS 4.8: a generic inner class named raw (without its own type
            // arguments) is a raw type whose enclosing type is erased too
            // (`Outer.Inner`, not `Outer<E>.Inner`).
            let is_raw_generic = matches!(
                type_ref.unannotated(),
                vlie_def::TypeRef::Named { type_args, .. } if type_args.is_empty()
            ) && !vlie_def::type_decl_in(db, view, tid)
                .type_params(db)
                .is_empty();
            if is_raw_generic {
                crate::supertypes::erased_enclosing(db, view, tid)
            } else {
                enclosing_type_of(db, view, tid, None, lexical)
            }
        }
    }
}

/// `ty`, a member's type read through a receiver whose enclosing type is
/// `outer`, with each enclosing class's type parameters replaced by the
/// arguments its level of `outer` gives it: on `Outer<String>.Inner<Integer>`,
/// `Outer`'s `T` becomes `String`. The receiver's own class's parameters are
/// left to the caller, which substitutes them from the receiver's `args`.
pub(crate) fn substitute_enclosing<'db>(
    db: &'db dyn Db,
    outer: Option<Type<'db>>,
    ty: Type<'db>,
) -> Type<'db> {
    let mut ty = ty;
    let mut level = outer;
    while let Some(enclosing) = level {
        let TypeKind::Applied { base, args, outer } = enclosing.kind(db) else {
            break;
        };
        if !args.is_empty() {
            let solved = type_args_as_types(db, *base, args);
            ty = substitute_owner_type_params(db, *base, ty, &solved, None);
        }
        level = *outer;
    }
    ty
}

/// `args`, which parameterize `owner`, as the types a substitution puts in
/// place of `owner`'s parameters: an exact or `? extends` argument its type.
/// A `? super` or unbounded argument leaves the parameter itself, which
/// assignment then neither confirms nor refutes, because the type javac would
/// capture there has no name here and `Object` would refute what javac
/// accepts.
pub(crate) fn type_args_as_types<'db>(
    db: &'db dyn Db,
    owner: vlie_salsa::TypeId<'db>,
    args: &[TypeArg<'db>],
) -> Vec<Type<'db>> {
    args.iter()
        .enumerate()
        .map(|(index, a)| match a {
            TypeArg::Invariant(t) | TypeArg::Covariant(t) => *t,
            TypeArg::Contravariant(_) | TypeArg::Star => Type::new(
                db,
                TypeKind::TypeParam {
                    owner,
                    index: index as u16,
                },
                Nullability::NotNull,
            ),
        })
        .collect()
}

/// Conditional operands and switch results share their enclosing invocation
/// or lambda result context (JLS 15.25.3, 15.28.1). Keep nested calls open
/// until the target is available, even across a mixture of the two forms.
fn add_poly_operands<'db>(
    body: &vlie_hir::Body<'db>,
    kotlin: bool,
    exprs: &mut FxHashSet<ExprId<'db>>,
) {
    let mut stack: Vec<_> = exprs.iter().copied().collect();
    while let Some(e) = stack.pop() {
        let mut add = |arm| {
            if exprs.insert(arm) {
                stack.push(arm);
            }
        };
        match &body.exprs[e] {
            vlie_hir::Expr::If {
                then_branch,
                else_branch: Some(other),
                ..
            } => {
                add(*then_branch);
                add(*other);
            }
            vlie_hir::Expr::Match { arms, .. } if kotlin => {
                for arm in arms {
                    add(arm.body);
                }
            }
            vlie_hir::Expr::Match {
                arms,
                is_expression: true,
                ..
            } => {
                for result in switch_results(body, arms) {
                    add(result);
                }
            }
            vlie_hir::Expr::Try { body, catches, .. } if kotlin => {
                add(*body);
                for catch in catches {
                    add(catch.body);
                }
            }
            vlie_hir::Expr::Elvis { expr, fallback } if kotlin => {
                add(*expr);
                add(*fallback);
            }
            vlie_hir::Expr::Block { tail: Some(t), .. } if kotlin => {
                add(*t);
            }
            vlie_hir::Expr::Annotated { expr, .. } if kotlin => {
                add(*expr);
            }
            _ => {}
        }
    }
}

/// The result expressions of a switch expression's `arms` (JLS 15.28.1):
/// each arm's expression, and the value of each `yield` its block holds, out
/// of a nested switch expression, lambda or class body. An arm that throws
/// gives none.
pub(crate) fn switch_results<'db>(
    body: &vlie_hir::Body<'db>,
    arms: &[vlie_hir::MatchArm<'db>],
) -> Vec<ExprId<'db>> {
    use vlie_hir::{Expr, HirNode, each_child};
    let mut results = Vec::new();
    for arm in arms {
        match &body.exprs[arm.body] {
            Expr::Throw(_) => {}
            Expr::Yield { value } => results.push(*value),
            Expr::Block { .. } => {
                let mut work = vec![HirNode::Expr(arm.body)];
                while let Some(node) = work.pop() {
                    if let HirNode::Expr(e) = node {
                        match &body.exprs[e] {
                            Expr::Yield { value } => {
                                results.push(*value);
                                continue;
                            }
                            Expr::Lambda { .. }
                            | Expr::NewAnonymous { .. }
                            | Expr::Match {
                                is_expression: true,
                                ..
                            } => continue,
                            _ => {}
                        }
                    }
                    each_child(body, node, |c| work.push(c));
                }
            }
            _ => results.push(arm.body),
        }
    }
    results
}

/// A written Kotlin block, distinguished from synthetic blocks that lower
/// value expressions such as `when (val x = e) { ... }`.
fn is_written_kotlin_block<'db>(bwsm: &BodyWithSourceMap<'db>, body: ExprId<'db>) -> bool {
    bwsm.source_map
        .expr_source(body)
        .and_then(|p| p.as_ref())
        .is_some_and(|ptr| ptr.kind() == vlie_common::SyntaxKind::KT_BLOCK)
}

/// The result expressions of every lambda in the body, excluding returns
/// belonging to nested lambdas.
fn lambda_result_expressions<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    kotlin: bool,
) -> FxHashSet<ExprId<'db>> {
    use vlie_hir::{Expr, HirNode, each_child};
    let body = &bwsm.body;
    let mut results = FxHashSet::default();
    for (lambda, e) in body.exprs.iter() {
        let Expr::Lambda {
            body: lambda_body, ..
        } = e
        else {
            continue;
        };
        if !matches!(body.exprs[*lambda_body], Expr::Block { .. }) {
            results.insert(*lambda_body);
            continue;
        }
        if kotlin
            && !(bwsm.is_function_expression(lambda) && is_written_kotlin_block(bwsm, *lambda_body))
        {
            let mut tail = *lambda_body;
            while let Expr::Block {
                tail: Some(next), ..
            } = body.exprs[tail]
            {
                tail = next;
            }
            results.insert(tail);
        }
        let mut work = vec![HirNode::Expr(*lambda_body)];
        while let Some(node) = work.pop() {
            if let HirNode::Expr(e) = node {
                match &body.exprs[e] {
                    Expr::Lambda { .. } => continue,
                    Expr::Return { value: Some(v), .. } => {
                        results.insert(*v);
                    }
                    _ => {}
                }
            }
            each_child(body, node, |c| work.push(c));
        }
    }
    results
}

/// Every expression of `body` whose value a Kotlin branching expression can
/// have: the last expression of a block, and the block itself.
fn branch_result_expressions<'db>(body: &vlie_hir::Body<'db>) -> FxHashSet<ExprId<'db>> {
    use vlie_hir::Expr;
    let mut results = FxHashSet::default();
    let mut work: Vec<ExprId<'db>> = Vec::new();
    for (_, e) in body.exprs.iter() {
        match e {
            Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => work.extend([*then_branch, *else_branch]),
            Expr::Match { arms, .. } => work.extend(arms.iter().map(|arm| arm.body)),
            Expr::Elvis { expr, fallback } => work.extend([*expr, *fallback]),
            Expr::Try { body, catches, .. } => {
                work.push(*body);
                work.extend(catches.iter().map(|catch| catch.body));
            }
            _ => {}
        }
    }
    while let Some(result) = work.pop() {
        results.insert(result);
        if let Expr::Block {
            tail: Some(inner), ..
        }
        | Expr::Annotated { expr: inner, .. } = &body.exprs[result]
        {
            work.push(*inner);
        }
    }
    results
}

/// A transparent wrapper carries the completion state of its result.
pub(crate) fn branch_result_is_postponed<'db>(
    body: &vlie_hir::Body<'db>,
    postponed: &FxHashSet<ExprId<'db>>,
    mut expr: ExprId<'db>,
) -> bool {
    use vlie_hir::Expr;
    loop {
        match body.exprs[expr] {
            Expr::Block {
                tail: Some(inner), ..
            }
            | Expr::Annotated { expr: inner, .. } => expr = inner,
            _ => return postponed.contains(&expr),
        }
    }
}

/// A class file's type variable `name` as a type parameter of `class` or of a
/// class around it, innermost first (JLS 6.4.1), or the error type when none
/// declares it. A type variable never names a class, so no import or package
/// lookup applies.
fn class_type_variable<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    class: Option<vlie_salsa::TypeId<'db>>,
    name: &str,
    nullable: Nullability,
) -> Type<'db> {
    let Some(class) = class else {
        return Type::new_error(db);
    };
    if let Some(index) = vlie_hir::class_type_params(db, view, class)
        .iter()
        .position(|tp| tp.name.as_str() == name)
    {
        return Type::new(
            db,
            TypeKind::TypeParam {
                owner: class,
                index: index as u16,
            },
            nullable,
        );
    }
    enclosing_class_type_param(db, view, class, name, nullable)
        .unwrap_or_else(|| Type::new_error(db))
}

fn enclosing_class_type_param<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    class: vlie_salsa::TypeId<'db>,
    name: &str,
    nullable: Nullability,
) -> Option<Type<'db>> {
    // Source Kotlin names cannot capture parameters across a non-inner
    // class. Class-file signatures already encode explicit type variables.
    let parameters = match class.origin(db) {
        vlie_salsa::DeclOrigin::Source(file) => vlie_def::TypeParameterScope::for_file(db, file),
        _ => vlie_def::TypeParameterScope::All,
    };
    let mut parameters = parameters.outside(db, view, class);
    let enclosing =
        std::iter::successors(vlie_def::enclosing_class_type_id_in(db, view, class), |c| {
            vlie_def::enclosing_class_type_id_in(db, view, *c)
        });
    for enclosing in enclosing {
        if !parameters.includes() {
            break;
        }
        if let Some(index) = vlie_hir::class_type_params(db, view, enclosing)
            .iter()
            .position(|tp| tp.name.as_str() == name)
        {
            return Some(Type::new(
                db,
                TypeKind::TypeParam {
                    owner: enclosing,
                    index: index as u16,
                },
                nullable,
            ));
        }
        parameters = parameters.outside(db, view, enclosing);
    }
    None
}

/// The arguments of `enclosing` as an unqualified name of one of its member
/// classes, written in `lexical`, sees them: from the innermost class around
/// `lexical`, itself included, that is `enclosing`, which gives its own type
/// parameters, or that inherits from `enclosing`, which gives the arguments
/// its clauses do. A raw clause on the way, or no such class, gives none.
fn enclosing_args_seen_from<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    lexical: vlie_salsa::TypeId<'db>,
    enclosing: vlie_salsa::TypeId<'db>,
) -> Box<[TypeArg<'db>]> {
    let own_params = |class: vlie_salsa::TypeId<'db>| -> Box<[TypeArg<'db>]> {
        (0..vlie_hir::class_type_params(db, view, class).len() as u16)
            .map(|index| {
                TypeArg::Invariant(Type::new(
                    db,
                    TypeKind::TypeParam {
                        owner: class,
                        index,
                    },
                    Nullability::NotNull,
                ))
            })
            .collect()
    };
    for class in std::iter::successors(Some(lexical), |c| {
        crate::supertypes::lexically_enclosing_class(db, *c)
    }) {
        if class == enclosing {
            return own_params(class);
        }
        match crate::supertypes::supertype_view(db, view, class, &own_params(class), enclosing) {
            Some(crate::supertypes::SupertypeView::Args(args)) => return args,
            Some(crate::supertypes::SupertypeView::Raw) => return Box::default(),
            None => {}
        }
    }
    Box::default()
}

/// Resolve a `TypeRef` to a `Type`, covering primitives, named types, nullable, arrays, etc.
/// The type of a primitive keyword, as Java declares it. Kotlin source has
/// none, so a Kotlin reader of one reads a Java declaration, whose types
/// [`canonicalize_type_in_view`] gives it.
pub(crate) fn primitive_type<'db>(
    db: &'db dyn Db,
    primitive: vlie_def::PrimitiveType,
) -> Type<'db> {
    use vlie_def::PrimitiveType as DefPrim;
    let p = match primitive {
        DefPrim::Boolean => PrimitiveType::Boolean,
        DefPrim::Byte => PrimitiveType::Byte,
        DefPrim::Short => PrimitiveType::Short,
        DefPrim::Int => PrimitiveType::Int,
        DefPrim::Long => PrimitiveType::Long,
        DefPrim::Float => PrimitiveType::Float,
        DefPrim::Double => PrimitiveType::Double,
        DefPrim::Char => PrimitiveType::Char,
        DefPrim::Void => return Type::new_unit(db),
    };
    Type::new_primitive(db, p)
}

/// The class view of the compilation whose file `file_import_map` is: a type
/// reference resolved through a file's imports reads its library classes as
/// that file's compilation does (ADR-0620).
fn view_of_import_map<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
) -> vlie_def::ClassViewKey<'db> {
    vlie_def::ClassViewKey::of_file(db, file_import_map.file)
}

/// The type `base<args>`, a member of `outer`. `kotlin.Nothing` is the bottom
/// type, which has no members and is below every other.
pub(crate) fn class_type<'db>(
    db: &'db dyn Db,
    base: vlie_salsa::TypeId<'db>,
    args: Box<[TypeArg<'db>]>,
    outer: Option<Type<'db>>,
    nullability: Nullability,
) -> Type<'db> {
    let kind = if base.is(db, vlie_salsa::WellKnownType::KotlinNothing) {
        TypeKind::Never
    } else {
        TypeKind::Applied { base, args, outer }
    };
    Type::new(db, kind, nullability)
}

const MAX_TYPE_REF_DEPTH: usize = 512;

#[derive(Clone, Copy)]
struct AliasExpansionGuard {
    remaining_nodes: usize,
    remaining_depth: usize,
    type_depth: usize,
    alias_expanded: bool,
}

impl AliasExpansionGuard {
    fn new() -> Self {
        Self {
            remaining_nodes: vlie_def::MAX_ALIAS_EXPANSION_NODES,
            remaining_depth: vlie_def::MAX_ALIAS_EXPANSION_DEPTH,
            type_depth: 0,
            alias_expanded: false,
        }
    }
}

struct NodeDepthGuard<'a>(&'a std::cell::Cell<AliasExpansionGuard>);

impl Drop for NodeDepthGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.0.get();
        state.type_depth -= 1;
        self.0.set(state);
    }
}

fn guard_enter_node(cell: &std::cell::Cell<AliasExpansionGuard>) -> Option<NodeDepthGuard<'_>> {
    let mut state = cell.get();
    if state.type_depth >= MAX_TYPE_REF_DEPTH {
        return None;
    }
    if state.alias_expanded {
        let next = state.remaining_nodes.checked_sub(1)?;
        state.remaining_nodes = next;
    }
    state.type_depth += 1;
    cell.set(state);
    Some(NodeDepthGuard(cell))
}

fn wildcard_object_type<'db>(db: &'db dyn Db, view: vlie_def::ClassViewKey<'db>) -> Type<'db> {
    let base =
        vlie_def::resolve_type_id_in_view(db, view, "java.lang", "Object").unwrap_or_else(|| {
            vlie_salsa::TypeId::new(
                db,
                vlie_salsa::DeclOrigin::Error,
                vlie_salsa::FqName::from_segments("java.lang", &["Object"]),
            )
        });
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        Nullability::Unknown,
    )
}

fn guard_enter_alias(cell: &std::cell::Cell<AliasExpansionGuard>) -> bool {
    let mut state = cell.get();
    state.alias_expanded = true;
    let (Some(nodes), Some(depth)) = (
        state.remaining_nodes.checked_sub(1),
        state.remaining_depth.checked_sub(1),
    ) else {
        cell.set(state);
        return false;
    };
    state.remaining_nodes = nodes;
    state.remaining_depth = depth;
    cell.set(state);
    true
}

fn guard_leave_alias(cell: &std::cell::Cell<AliasExpansionGuard>) {
    let mut state = cell.get();
    state.remaining_depth += 1;
    cell.set(state);
}

pub(crate) fn resolve_type_ref_impl<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_def::TypeRef,
) -> Type<'db> {
    let guard = std::cell::Cell::new(AliasExpansionGuard::new());
    resolve_type_ref_impl_bounded(db, file_import_map, type_ref, &guard)
}

fn resolve_type_ref_impl_bounded<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_def::TypeRef,
    guard: &std::cell::Cell<AliasExpansionGuard>,
) -> Type<'db> {
    use vlie_def::TypeRef;
    let Some(_depth_guard) = guard_enter_node(guard) else {
        return Type::new_error(db);
    };
    match type_ref {
        TypeRef::Primitive(p) => primitive_type(db, *p),
        TypeRef::Named {
            nullable,
            type_args,
            ..
        } => {
            if let Some(aliased) = vlie_def::expand_type_alias(db, file_import_map.file, type_ref) {
                if !guard_enter_alias(guard) {
                    return Type::new_error(db);
                }
                let resolved = resolve_type_ref_impl_bounded(db, file_import_map, &aliased, guard);
                guard_leave_alias(guard);
                return resolved;
            }
            let type_id = vlie_resolve::resolve_type_ref_to_id(db, file_import_map, type_ref);
            match type_id {
                Some(tid) => {
                    let resolve_arg =
                        |a: &TypeRef| resolve_type_arg_bounded(db, file_import_map, a, guard);
                    let args: Box<[TypeArg<'db>]> = type_args.iter().map(resolve_arg).collect();
                    let view = view_of_import_map(db, file_import_map);
                    let outer = enclosing_type_of_ref(db, view, tid, type_ref, None, &|q| {
                        resolve_type_ref_impl_bounded(db, file_import_map, q, guard)
                    });
                    class_type(db, tid, args, outer, *nullable)
                }
                None => Type::new_error(db),
            }
        }
        TypeRef::Array { element, nullable } => {
            let elem_ty = resolve_type_ref_impl_bounded(db, file_import_map, element, guard);
            Type::new(db, TypeKind::Array(elem_ty), *nullable)
        }
        TypeRef::Annotated { inner, .. } => {
            resolve_type_ref_impl_bounded(db, file_import_map, inner, guard)
        }
        TypeRef::DefinitelyNonNull(inner) => {
            let ty = resolve_type_ref_impl_bounded(db, file_import_map, inner, guard);
            crate::kotlin_view::definitely_non_null(db, view_of_import_map(db, file_import_map), ty)
        }
        TypeRef::Function {
            context,
            params,
            ret,
            suspend,
            receiver,
            nullable,
        } => {
            let receiver_ty = receiver
                .as_deref()
                .map(|r| resolve_type_ref_impl_bounded(db, file_import_map, r, guard));
            let params_ty: Box<[Type<'db>]> = context
                .iter()
                .chain(params.iter())
                .map(|p| resolve_type_ref_impl_bounded(db, file_import_map, p, guard))
                .collect();
            let ret_ty = resolve_type_ref_impl_bounded(db, file_import_map, ret, guard);
            Type::new(
                db,
                TypeKind::Function {
                    receiver: receiver_ty,
                    params: params_ty,
                    ret: ret_ty,
                    suspend: *suspend,
                },
                *nullable,
            )
        }
        TypeRef::Wildcard { bound } => match bound {
            Some((vlie_def::WildcardBound::Extends, t)) => {
                resolve_type_ref_impl_bounded(db, file_import_map, t, guard)
            }
            None | Some((vlie_def::WildcardBound::Super, _)) => {
                wildcard_object_type(db, view_of_import_map(db, file_import_map))
            }
        },
        TypeRef::Intersection(parts) => {
            let tys: Box<[Type<'db>]> = parts
                .iter()
                .map(|p| resolve_type_ref_impl_bounded(db, file_import_map, p, guard))
                .collect();
            // An unannotated Java intersection bound (`T extends A & B`) has no
            // explicit nullability of its own, matching every other
            // unannotated-reference arm here (e.g. `Named`'s `*nullable`).
            // Hardcoding `NotNull` made an ordinary platform-typed argument
            // (`Unknown`) fail nullability-compatibility checking before its
            // members were ever compared against the bound, producing false
            // "does not conform to declared bounds" diagnostics (J10003).
            Type::new(db, TypeKind::Intersection(tys), Nullability::Unknown)
        }
        // A class file's type variable names a type parameter, and this
        // resolution has no type-parameter scope to find it in.
        TypeRef::TypeVariable { .. } | TypeRef::Error => Type::new_error(db),
    }
}

/// Resolve a `TypeRef` to a `Type`, additionally trying one of `owner`'s own
/// nested types (declared directly, or *inherited* from a superclass — JLS
/// §6.5.5) for any bare (unqualified) `Named` reference ordinary import-based
/// resolution can't find.
///
/// `resolve_type_ref_impl` itself carries no notion of "the enclosing class"
/// at all, so it never attempts this — including recursively, for a nested
/// type used as a *type argument* (`List<Worker>`'s `Worker`, not just a bare
/// `Worker`). A handful of declaration-position callers (`resolve_param_type_ref`,
/// `resolve_member_type_ref`, the `walk::resolve` local-var/catch/cast/new-expr
/// helpers) previously reimplemented this fallback for a `TypeRef`'s own outer
/// name only, missing the identical gap one level down whenever the nested
/// type appeared as a type argument instead — `List<Worker> threads` resolved
/// to `List<Error>` even after those fixes landed.
pub fn resolve_type_ref_with_owner<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_def::TypeRef,
    owner: Option<vlie_salsa::TypeId<'db>>,
) -> Type<'db> {
    let guard = std::cell::Cell::new(AliasExpansionGuard::new());
    resolve_type_ref_with_owner_bounded(db, file_import_map, type_ref, owner, &guard)
}

fn resolve_type_ref_with_owner_bounded<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_def::TypeRef,
    owner: Option<vlie_salsa::TypeId<'db>>,
    guard: &std::cell::Cell<AliasExpansionGuard>,
) -> Type<'db> {
    use vlie_def::TypeRef;
    let Some(_depth_guard) = guard_enter_node(guard) else {
        return Type::new_error(db);
    };
    let view = view_of_import_map(db, file_import_map);
    match type_ref {
        TypeRef::Primitive(p) => primitive_type(db, *p),
        TypeRef::Named {
            qualifier,
            name,
            nullable,
            type_args,
            ..
        } => {
            // A bare reference to `owner`'s own declared type parameter (`E` in
            // `E get()` or `void set(E v)`, read from inside the declaring
            // class itself, with no concrete receiver in scope to substitute
            // it) has no entry in the workspace type index — ordinary
            // resolution below would read it as `Error`, which then silently
            // breaks return-type propagation and overload-candidate matching
            // for every bare self-call a generic class makes to its own
            // generic members. Representing it as `TypeParam { owner, index }`
            // using the class's own real `TypeId` (rather than a synthetic
            // per-call placeholder) is self-consistent within the class body
            // and is exactly the shape `type_param_bounds`/`display_type_param`
            // already expect when introspecting a type parameter's owner.
            if qualifier.is_empty()
                && type_args.is_empty()
                && let Some(o) = owner
                && let Some(index) = vlie_hir::class_type_params(db, view, o)
                    .iter()
                    .position(|tp| tp.name.as_str() == name.as_str())
            {
                return Type::new(
                    db,
                    TypeKind::TypeParam {
                        owner: o,
                        index: index as u16,
                    },
                    *nullable,
                );
            }
            // JLS §6.5.5/§6.4.1: a member type declared or inherited by the
            // enclosing class `owner` shadows a same-package top-level type
            // (and a single-type import) of the same simple name — so the
            // nested-type lookup must run *before* ordinary import/package
            // resolution, not only as a fallback when that finds nothing.
            // Checking `owner` first here (previously last) is what fixes,
            // e.g., a bare `Item` inside `Queue`'s own body resolving to an
            // unrelated same-package top-level `interface Item` instead of
            // `Queue`'s own nested `class Item` when both exist.
            if let Some(o) = owner
                && let Some(aliased) = expand_member_alias(db, file_import_map, o, type_ref)
            {
                if !guard_enter_alias(guard) {
                    return Type::new_error(db);
                }
                let resolved = resolve_type_ref_with_owner_bounded(
                    db,
                    file_import_map,
                    &aliased,
                    owner,
                    guard,
                );
                guard_leave_alias(guard);
                return resolved;
            }
            let nested = qualifier
                .is_empty()
                .then_some(owner)
                .flatten()
                .and_then(|o| resolve_nested_in_lexical_scope(db, view, o, name.as_str()));
            if nested.is_none()
                && qualifier.is_empty()
                && type_args.is_empty()
                && let Some(o) = owner
                && let Some(tp) = enclosing_class_type_param(db, view, o, name.as_str(), *nullable)
            {
                return tp;
            }
            if nested.is_none()
                && let Some(aliased) =
                    vlie_def::expand_type_alias(db, file_import_map.file, type_ref)
            {
                if !guard_enter_alias(guard) {
                    return Type::new_error(db);
                }
                let resolved = resolve_type_ref_with_owner_bounded(
                    db,
                    file_import_map,
                    &aliased,
                    owner,
                    guard,
                );
                guard_leave_alias(guard);
                return resolved;
            }
            let type_id = nested
                .or_else(|| vlie_resolve::resolve_type_ref_to_id(db, file_import_map, type_ref))
                .or_else(|| {
                    owner.and_then(|o| {
                        resolve_qualified_in_lexical_scope(
                            db,
                            file_import_map,
                            view,
                            o,
                            type_ref,
                            qualifier,
                            name,
                        )
                    })
                });
            match type_id {
                Some(tid) => {
                    let resolve_arg = |a: &TypeRef| {
                        resolve_type_arg_with_owner_bounded(db, file_import_map, a, owner, guard)
                    };
                    let args: Box<[TypeArg<'db>]> = type_args.iter().map(resolve_arg).collect();
                    let outer = enclosing_type_of_ref(db, view, tid, type_ref, owner, &|q| {
                        resolve_type_ref_with_owner_bounded(db, file_import_map, q, owner, guard)
                    });
                    class_type(db, tid, args, outer, *nullable)
                }
                None => Type::new_error(db),
            }
        }
        TypeRef::Array { element, nullable } => {
            let elem_ty =
                resolve_type_ref_with_owner_bounded(db, file_import_map, element, owner, guard);
            Type::new(db, TypeKind::Array(elem_ty), *nullable)
        }
        TypeRef::Annotated { inner, .. } => {
            resolve_type_ref_with_owner_bounded(db, file_import_map, inner, owner, guard)
        }
        TypeRef::DefinitelyNonNull(inner) => {
            let ty = resolve_type_ref_with_owner_bounded(db, file_import_map, inner, owner, guard);
            crate::kotlin_view::definitely_non_null(db, view_of_import_map(db, file_import_map), ty)
        }
        TypeRef::Function {
            context,
            params,
            ret,
            suspend,
            receiver,
            nullable,
        } => {
            let receiver_ty = receiver
                .as_deref()
                .map(|r| resolve_type_ref_with_owner_bounded(db, file_import_map, r, owner, guard));
            let params_ty: Box<[Type<'db>]> = context
                .iter()
                .chain(params.iter())
                .map(|p| resolve_type_ref_with_owner_bounded(db, file_import_map, p, owner, guard))
                .collect();
            let ret_ty =
                resolve_type_ref_with_owner_bounded(db, file_import_map, ret, owner, guard);
            Type::new(
                db,
                TypeKind::Function {
                    receiver: receiver_ty,
                    params: params_ty,
                    ret: ret_ty,
                    suspend: *suspend,
                },
                *nullable,
            )
        }
        TypeRef::Wildcard { bound } => match bound {
            Some((vlie_def::WildcardBound::Extends, t)) => {
                resolve_type_ref_with_owner_bounded(db, file_import_map, t, owner, guard)
            }
            None | Some((vlie_def::WildcardBound::Super, _)) => wildcard_object_type(db, view),
        },
        TypeRef::Intersection(parts) => {
            let tys: Box<[Type<'db>]> = parts
                .iter()
                .map(|p| resolve_type_ref_with_owner_bounded(db, file_import_map, p, owner, guard))
                .collect();
            Type::new(db, TypeKind::Intersection(tys), Nullability::Unknown)
        }
        TypeRef::TypeVariable { name, nullable } => {
            class_type_variable(db, view, owner, name.as_str(), *nullable)
        }
        TypeRef::Error => Type::new_error(db),
    }
}

/// Like `resolve_type_arg` but resolving each sub-`TypeRef` via
/// `resolve_type_ref_with_owner_bounded` instead of `resolve_type_ref_impl_bounded`.
fn resolve_type_arg_with_owner_bounded<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_def::TypeRef,
    owner: Option<vlie_salsa::TypeId<'db>>,
    guard: &std::cell::Cell<AliasExpansionGuard>,
) -> TypeArg<'db> {
    use vlie_def::{TypeRef, WildcardBound};
    match type_ref.unannotated() {
        TypeRef::Wildcard { bound: None } => TypeArg::Star,
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, t)),
        } => TypeArg::Covariant(resolve_type_ref_with_owner_bounded(
            db,
            file_import_map,
            t,
            owner,
            guard,
        )),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, t)),
        } => TypeArg::Contravariant(resolve_type_ref_with_owner_bounded(
            db,
            file_import_map,
            t,
            owner,
            guard,
        )),
        other => TypeArg::Invariant(resolve_type_ref_with_owner_bounded(
            db,
            file_import_map,
            other,
            owner,
            guard,
        )),
    }
}

/// A second, independently-tagged type-param name set consulted alongside a
/// call's primary `type_param_names` — the enclosing generic class's own type
/// parameters (e.g. `RingBuffer<E>`'s `E`), keyed to their own `owner` so a
/// nested reference to *both* a class-level and a method-level type param in
/// the same type (`EventTranslatorTwoArg<E, A, B>` inside `<A, B> void
/// publishEvent(EventTranslatorTwoArg<E, A, B> translator, ...)`) resolves
/// each name to the right placeholder instead of the class-level one falling
/// through to `Error`.
pub(crate) type EnclosingTypeParams<'a, 'db> =
    Option<(&'a [(&'a str, u16)], vlie_salsa::TypeId<'db>)>;

/// An extra, innermost naming scope consulted before imports and enclosing
/// classes: a bare simple name that a function body declares.
///
/// Local classes live in a function body's `local_classes` list, which the
/// ordinary import/lexical resolution path cannot see — so without this a
/// local class's own `extends`/`implements` clause could not name a sibling
/// local class at all (`class TM extends GM {}` inside one method body).
/// JLS §6.5.5.1 makes the innermost scope win, hence "before".
pub(crate) type LocalTypeLookup<'a, 'db> = Option<&'a dyn Fn(&str) -> Option<BodyTypeName<'db>>>;

/// What a simple type name written in a function body names in the body's
/// own scope (JLS 6.3): a local class declared there, or a type variable of
/// the method declaring the body, which a local class's `extends` clause
/// reads (`class Loc extends Out<B> {}` inside `<B> void m()`).
#[derive(Copy, Clone, Debug)]
pub(crate) enum BodyTypeName<'db> {
    /// A local class.
    Class(vlie_salsa::TypeId<'db>),
    /// A type variable: the `index`-th type parameter of `owner`.
    TypeVariable {
        /// The type parameter's owner, as its `TypeKind::TypeParam` carries.
        owner: vlie_salsa::TypeId<'db>,
        /// The type parameter's position in its owner's list.
        index: u16,
    },
}

/// The type `type_ref` stands for when it names a typealias of `owner` or of
/// a class around it, as `owner`'s own code sees them.
fn expand_member_alias<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    owner: vlie_salsa::TypeId<'db>,
    type_ref: &vlie_def::TypeRef,
) -> Option<vlie_def::TypeRef> {
    if !file_import_map.language.is_kotlin() {
        return None;
    }
    let enclosing = vlie_def::class_and_enclosing(db, owner);
    vlie_def::expand_enclosing_type_alias(db, file_import_map.file, &enclosing, type_ref)
}

/// A simple type name resolved in `owner`'s own lexical scope: `owner`'s
/// nested types first, then each lexically enclosing class's, working
/// outward (JLS §6.5.5/§6.4.1).
///
/// A *sibling* nested type is otherwise unreachable — `RightProjection`
/// named bare from inside `Either.RightProjection`, where it is declared on
/// the enclosing `Either` — because a lookup that only descends into `owner`
/// never sees it and ordinary import resolution can never see a nested type
/// that was never imported. `Either.RightProjection.flatMap`'s
/// `Function<? super R, ? extends RightProjection<L, ? extends U>>` then
/// resolved to `Function<? super R, ? extends Error>`, leaving the method's
/// own `U` with nothing to bind against.
fn resolve_nested_in_lexical_scope<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: vlie_salsa::TypeId<'db>,
    name: &str,
) -> Option<vlie_salsa::TypeId<'db>> {
    let mut current = Some(owner);
    while let Some(o) = current {
        // A local or anonymous class's member types live in its declaring
        // body, which `vlie_def` can't read.
        if let Some(tid) = vlie_hir::local_or_anon_member_type(db, o, name) {
            return Some(tid);
        }
        if let Some(tid) = vlie_resolve::resolve_nested_type_in(db, view, o, name).type_id() {
            return Some(tid);
        }
        // Strictly shrinks the class path each step, so this terminates.
        let fqn = o.fqn(db);
        current = (fqn.class_path.len() > 1).then(|| {
            vlie_salsa::TypeId::new(
                db,
                o.origin(db),
                vlie_salsa::FqName::new(
                    fqn.package.clone(),
                    fqn.class_path[..fqn.class_path.len() - 1].into(),
                ),
            )
        });
    }
    None
}

/// Resolve an `Outer.Inner`-shaped name whose *qualifier* is itself reachable
/// only through the enclosing-class chain (JLS §6.5.5).
///
/// `ImmutableAccount.Builder`, written as the return type of a method declared
/// inside `ImmutableAccount` — itself a nested class of the test class — names
/// a sibling nested type through a qualifier that is neither imported nor a
/// top-level type of the file's package, so ordinary import/package resolution
/// cannot see it at any step and the whole reference collapses to `Error`.
/// Every call chained onto that method (`builder().id(1L).build()`) then loses
/// its receiver.
///
/// Applied only after ordinary resolution has already failed, so an
/// `a.b.Named` that a package prefix or an import already resolves keeps
/// exactly the type it had.
fn resolve_qualified_in_lexical_scope<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    view: vlie_def::ClassViewKey<'db>,
    owner: vlie_salsa::TypeId<'db>,
    type_ref: &vlie_def::TypeRef,
    qualifier: &[vlie_def::Name],
    name: &vlie_def::Name,
) -> Option<vlie_salsa::TypeId<'db>> {
    let head = qualifier.first()?;
    // A head the lexical scope declares shadows every other type of its name
    // (JLS 6.4.1), so a segment missing below it leaves the name unresolved.
    if let Some(current) = resolve_nested_in_lexical_scope(db, view, owner, head.as_str()) {
        return member_type_path(db, view, current, qualifier[1..].iter().chain([name]));
    }
    let class_path = &owner.fqn(db).class_path;
    if !class_path.is_empty() {
        return vlie_resolve::resolve_type_ref_to_id_in_class_scope(
            db,
            file_import_map,
            type_ref,
            class_path,
        );
    }
    None
}

/// The member type `segments` name in turn below `start`, each declared or
/// inherited by the one before it; `None` at the first segment no type
/// has.
fn member_type_path<'a, 'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    start: vlie_salsa::TypeId<'db>,
    segments: impl Iterator<Item = &'a vlie_def::Name>,
) -> Option<vlie_salsa::TypeId<'db>> {
    let mut current = start;
    for seg in segments {
        current = crate::supertypes::nested_type_in(db, view, current, seg.as_str())?;
    }
    Some(current)
}

/// [`resolve_type_ref_with_type_params_scoped`] with no local-class scope —
/// the common case, for every caller that is not resolving a declaration
/// written inside a function body.
pub(crate) fn resolve_type_ref_with_type_params<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_def::TypeRef,
    type_param_names: &[(&str, u16)],
    owner: vlie_salsa::TypeId<'db>,
    enclosing: EnclosingTypeParams<'_, 'db>,
) -> Type<'db> {
    resolve_type_ref_with_type_params_scoped(
        db,
        file_import_map,
        type_ref,
        type_param_names,
        owner,
        enclosing,
        None,
    )
}

pub(crate) fn resolve_type_ref_with_type_params_scoped<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_def::TypeRef,
    type_param_names: &[(&str, u16)],
    owner: vlie_salsa::TypeId<'db>,
    enclosing: EnclosingTypeParams<'_, 'db>,
    local_lookup: LocalTypeLookup<'_, 'db>,
) -> Type<'db> {
    resolve_type_ref_with_optional_type_params_scoped(
        db,
        file_import_map,
        type_ref,
        Some((type_param_names, owner)),
        enclosing,
        local_lookup,
    )
}

/// Resolve `type_ref` with optional own type parameters (`own`), a body-local
/// scope (`local_lookup`), and an enclosing scope (`enclosing`), preserving
/// the JLS 6.4.1 precedence `own > local_lookup > enclosing`.
pub(crate) fn resolve_type_ref_with_optional_type_params_scoped<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_def::TypeRef,
    own: EnclosingTypeParams<'_, 'db>,
    enclosing: EnclosingTypeParams<'_, 'db>,
    local_lookup: LocalTypeLookup<'_, 'db>,
) -> Type<'db> {
    let alias_guard = std::cell::Cell::new(AliasExpansionGuard::new());
    resolve_signature_type_ref(
        db,
        SignatureTypeScope {
            view: view_of_import_map(db, file_import_map),
            imports: Some(file_import_map),
            local_lookup,
            alias_guard: &alias_guard,
        },
        type_ref,
        own,
        enclosing,
    )
}

/// Resolve a class-file signature in the reading class view. Its class names
/// are qualified and do not depend on a source file's imports.
pub(crate) fn resolve_classfile_type_ref<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    type_ref: &vlie_def::TypeRef,
    type_param_names: &[(&str, u16)],
    owner: vlie_salsa::TypeId<'db>,
    enclosing: EnclosingTypeParams<'_, 'db>,
) -> Type<'db> {
    let alias_guard = std::cell::Cell::new(AliasExpansionGuard::new());
    resolve_signature_type_ref(
        db,
        SignatureTypeScope {
            view,
            imports: None,
            local_lookup: None,
            alias_guard: &alias_guard,
        },
        type_ref,
        Some((type_param_names, owner)),
        enclosing,
    )
}

#[derive(Clone, Copy)]
struct SignatureTypeScope<'a, 'db> {
    view: vlie_def::ClassViewKey<'db>,
    imports: Option<&'a FileImportMap<'db>>,
    local_lookup: LocalTypeLookup<'a, 'db>,
    alias_guard: &'a std::cell::Cell<AliasExpansionGuard>,
}

/// Resolve the fully qualified name of a bytecode signature. Its qualifier
/// can contain both the package and enclosing classes.
fn qualified_signature_type_id<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    qualifier: &[vlie_def::Name],
    name: &vlie_def::Name,
) -> Option<vlie_salsa::TypeId<'db>> {
    let parts: Vec<_> = qualifier.iter().chain([name]).collect();
    for split in (0..parts.len()).rev() {
        let package = parts[..split]
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(".");
        let Some(class) =
            vlie_def::resolve_type_id_in_view(db, view, &package, parts[split].as_str())
        else {
            continue;
        };
        if let Some(resolved) =
            member_type_path(db, view, class, parts[split + 1..].iter().copied())
        {
            return Some(resolved);
        }
    }
    if view.source_view() == vlie_def::SourceView::Declared
        && let Some(tid) = vlie_def::kotlin_builtin_type_id_in_view(db, view, name.as_str())
    {
        let package = qualifier
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join(".");
        if tid.fqn_ref(db).package.as_str() == package {
            return Some(tid);
        }
    }
    None
}

fn resolve_signature_type_ref<'db>(
    db: &'db dyn Db,
    scope: SignatureTypeScope<'_, 'db>,
    type_ref: &vlie_def::TypeRef,
    own: EnclosingTypeParams<'_, 'db>,
    enclosing: EnclosingTypeParams<'_, 'db>,
) -> Type<'db> {
    use vlie_def::TypeRef;
    let Some(_depth_guard) = guard_enter_node(scope.alias_guard) else {
        return Type::new_error(db);
    };
    let view = scope.view;
    let local_lookup = scope.local_lookup;
    let resolve = |r: &TypeRef| resolve_signature_type_ref(db, scope, r, own, enclosing);
    let is_class_owner = |o: vlie_salsa::TypeId<'db>| {
        matches!(
            o.origin_ref(db),
            vlie_salsa::DeclOrigin::Source(_)
                | vlie_salsa::DeclOrigin::Bytecode
                | vlie_salsa::DeclOrigin::Local { .. }
                | vlie_salsa::DeclOrigin::Anonymous { .. }
        )
    };
    // Nested types and member aliases belong to `enclosing`, not `own`: a
    // class header (`class Graph<N extends Node> { static class Node {} }`,
    // JLS 6.3) passes `Graph` as `own` and must not see `Graph.Node`.
    let lexical = enclosing.map(|(_, o)| o).filter(|&o| is_class_owner(o));
    // Enclosing class type-parameter lookup walks outward from `own` when
    // `own` is a class (respecting static/non-inner boundaries on `own`), or
    // from `lexical` for a member/method/synthetic scope.
    let tp_scope_owner = own
        .map(|(_, o)| o)
        .filter(|&o| is_class_owner(o))
        .or(lexical);
    match type_ref {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            nullable,
            ..
        } => {
            let body_name = qualifier
                .is_empty()
                .then(|| local_lookup.and_then(|f| f(name.as_str())))
                .flatten();
            if qualifier.is_empty() && type_args.is_empty() {
                if let Some((type_param_names, owner)) = own
                    && let Some((_, index)) =
                        type_param_names.iter().find(|(n, _)| *n == name.as_str())
                {
                    return Type::new(
                        db,
                        TypeKind::TypeParam {
                            owner,
                            index: *index,
                        },
                        *nullable,
                    );
                }
                // The declaring method's or inner class's type variable shadows
                // the enclosing class's of the same name (JLS 6.4.1).
                if let Some(BodyTypeName::TypeVariable { owner, index }) = body_name {
                    return Type::new(db, TypeKind::TypeParam { owner, index }, *nullable);
                }
                if let Some((enclosing_names, enclosing_owner)) = enclosing
                    && let Some((_, index)) =
                        enclosing_names.iter().find(|(n, _)| *n == name.as_str())
                {
                    return Type::new(
                        db,
                        TypeKind::TypeParam {
                            owner: enclosing_owner,
                            index: *index,
                        },
                        *nullable,
                    );
                }
            }
            // A nested type of the enclosing class (`OfEntries` referenced
            // bare from a method inside `Maps.OfEntries<K, V, M>`, JLS
            // §6.5.5/§6.4.1) shadows a same-package top-level type of the
            // same simple name and isn't found by ordinary import/package
            // resolution at all otherwise — mirrors
            // `resolve_type_ref_with_owner`'s own nested-type-first check.
            // A local class declared in the enclosing body is the innermost
            // naming scope there is (JLS §6.5.5.1), so it is consulted before
            // the enclosing class's nested types and before imports.
            let type_id = if let Some(file_import_map) = scope.imports {
                let local_hit = match body_name {
                    Some(BodyTypeName::Class(tid)) => Some(tid),
                    _ => None,
                };
                if local_hit.is_none()
                    && let Some(owner_for_alias) = lexical
                    && let Some(aliased) =
                        expand_member_alias(db, file_import_map, owner_for_alias, type_ref)
                {
                    if !guard_enter_alias(scope.alias_guard) {
                        return Type::new_error(db);
                    }
                    let resolved = resolve(&aliased);
                    guard_leave_alias(scope.alias_guard);
                    return resolved;
                }
                let nested = local_hit.or_else(|| {
                    qualifier
                        .is_empty()
                        .then_some(lexical)
                        .flatten()
                        .and_then(|o| resolve_nested_in_lexical_scope(db, view, o, name.as_str()))
                });
                if nested.is_none()
                    && qualifier.is_empty()
                    && type_args.is_empty()
                    && let Some(owner_for_tp) = tp_scope_owner
                    && let Some(tp) =
                        enclosing_class_type_param(db, view, owner_for_tp, name.as_str(), *nullable)
                {
                    return tp;
                }
                if nested.is_none()
                    && let Some(aliased) =
                        vlie_def::expand_type_alias(db, file_import_map.file, type_ref)
                {
                    if !guard_enter_alias(scope.alias_guard) {
                        return Type::new_error(db);
                    }
                    let resolved = resolve(&aliased);
                    guard_leave_alias(scope.alias_guard);
                    return resolved;
                }
                let qualified_local = (!qualifier.is_empty())
                    .then(|| {
                        let head = qualifier.first()?;
                        match local_lookup?(head.as_str())? {
                            BodyTypeName::Class(start) => member_type_path(
                                db,
                                view,
                                start,
                                qualifier[1..].iter().chain([name]),
                            ),
                            BodyTypeName::TypeVariable { .. } => None,
                        }
                    })
                    .flatten();
                nested.or(qualified_local).or_else(|| {
                    vlie_resolve::resolve_type_ref_to_id(db, file_import_map, type_ref).or_else(
                        || {
                            lexical.and_then(|o| {
                                resolve_qualified_in_lexical_scope(
                                    db,
                                    file_import_map,
                                    view,
                                    o,
                                    type_ref,
                                    qualifier,
                                    name,
                                )
                            })
                        },
                    )
                })
            } else {
                if qualifier.is_empty()
                    && type_args.is_empty()
                    && let Some(owner_for_tp) = tp_scope_owner
                    && let Some(tp) =
                        enclosing_class_type_param(db, view, owner_for_tp, name.as_str(), *nullable)
                {
                    return tp;
                }
                qualified_signature_type_id(db, view, qualifier, name)
            };
            match type_id {
                Some(tid) => {
                    let resolve_arg = |a: &TypeRef| resolve_signature_type_arg(a, &resolve);
                    let args: Box<[TypeArg<'db>]> = type_args.iter().map(resolve_arg).collect();
                    let outer = enclosing_type_of_ref(db, view, tid, type_ref, lexical, &resolve);
                    class_type(db, tid, args, outer, *nullable)
                }
                None => Type::new_error(db),
            }
        }
        TypeRef::Array { element, nullable } => {
            let elem_ty = resolve(element);
            Type::new(db, TypeKind::Array(elem_ty), *nullable)
        }
        TypeRef::Annotated { inner, .. } => resolve(inner),
        TypeRef::DefinitelyNonNull(inner) => {
            let ty = resolve(inner);
            crate::kotlin_view::definitely_non_null(db, view, ty)
        }
        TypeRef::Function {
            context,
            params,
            ret,
            suspend,
            receiver,
            nullable,
        } => {
            let receiver_ty = receiver.as_deref().map(&resolve);
            let params_ty: Box<[Type<'db>]> =
                context.iter().chain(params.iter()).map(&resolve).collect();
            let ret_ty = resolve(ret);
            Type::new(
                db,
                TypeKind::Function {
                    receiver: receiver_ty,
                    params: params_ty,
                    ret: ret_ty,
                    suspend: *suspend,
                },
                *nullable,
            )
        }
        // The member's type parameters shadow the class's (JLS 6.4.1).
        TypeRef::TypeVariable { name, nullable } => {
            if let Some((type_param_names, owner)) = own
                && let Some((_, index)) = type_param_names.iter().find(|(n, _)| *n == name.as_str())
            {
                return Type::new(
                    db,
                    TypeKind::TypeParam {
                        owner,
                        index: *index,
                    },
                    *nullable,
                );
            }
            if let Some(BodyTypeName::TypeVariable { owner, index }) =
                local_lookup.and_then(|f| f(name.as_str()))
            {
                return Type::new(db, TypeKind::TypeParam { owner, index }, *nullable);
            }
            if let Some((names, enclosing_owner)) = enclosing
                && let Some((_, index)) = names.iter().find(|(n, _)| *n == name.as_str())
            {
                return Type::new(
                    db,
                    TypeKind::TypeParam {
                        owner: enclosing_owner,
                        index: *index,
                    },
                    *nullable,
                );
            }
            class_type_variable(db, view, tp_scope_owner, name.as_str(), *nullable)
        }
        // Each type of an intersection sees the same type parameters, so
        // `N extends Node & Generic<N>` names `N` in its second bound.
        TypeRef::Intersection(parts) => {
            let tys: Box<[Type<'db>]> = parts.iter().map(&resolve).collect();
            Type::new(db, TypeKind::Intersection(tys), Nullability::Unknown)
        }
        TypeRef::Primitive(p) => primitive_type(db, *p),
        TypeRef::Wildcard { bound } => match bound {
            Some((vlie_def::WildcardBound::Extends, t)) => resolve(t),
            None | Some((vlie_def::WildcardBound::Super, _)) => wildcard_object_type(db, view),
        },
        TypeRef::Error => Type::new_error(db),
    }
}

/// Map a `TypeRef` used as a type argument to a `TypeArg`, preserving wildcard variance.
///
/// `List<?>` → `Star`, `List<? extends T>` → `Covariant(T)`, `List<? super T>` →
/// `Contravariant(T)`. Kotlin `out T` / `in T` type arguments (lowered as
/// `Wildcard { Extends }` / `Wildcard { Super }`) are handled the same way.
fn resolve_type_arg_bounded<'db>(
    db: &'db dyn Db,
    file_import_map: &FileImportMap<'db>,
    type_ref: &vlie_def::TypeRef,
    guard: &std::cell::Cell<AliasExpansionGuard>,
) -> TypeArg<'db> {
    use vlie_def::{TypeRef, WildcardBound};
    match type_ref.unannotated() {
        TypeRef::Wildcard { bound: None } => TypeArg::Star,
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, t)),
        } => TypeArg::Covariant(resolve_type_ref_impl_bounded(db, file_import_map, t, guard)),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, t)),
        } => TypeArg::Contravariant(resolve_type_ref_impl_bounded(db, file_import_map, t, guard)),
        other => TypeArg::Invariant(resolve_type_ref_impl_bounded(
            db,
            file_import_map,
            other,
            guard,
        )),
    }
}

/// Preserve wildcard variance while resolving a signature's type arguments.
pub(crate) fn resolve_signature_type_arg<'db>(
    type_ref: &vlie_def::TypeRef,
    resolve: &impl Fn(&vlie_def::TypeRef) -> Type<'db>,
) -> TypeArg<'db> {
    use vlie_def::{TypeRef, WildcardBound};
    match type_ref.unannotated() {
        TypeRef::Wildcard { bound: None } => TypeArg::Star,
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, t)),
        } => TypeArg::Covariant(resolve(t)),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, t)),
        } => TypeArg::Contravariant(resolve(t)),
        other => TypeArg::Invariant(resolve(other)),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::Arc;

    use vlie_def::{ClassViewKey, declared_nested_type_id_in, resolve_type_id_in_view};
    use vlie_salsa::{
        ClasspathInput, Compilation, CompilationId, FileCompilations, Language, TestDb,
    };
    use vlie_types::{Nullability, Type, TypeKind};

    use super::{
        enclosing_class_type_param, rename_owner_type_params, substitute_owner_type_params,
    };

    #[test]
    fn declaration_renaming_preserves_occurrence_nullability() {
        let db = TestDb::new();
        let db = db.db();
        let owner = |name| {
            vlie_salsa::TypeId::new(
                db,
                vlie_salsa::DeclOrigin::Source(vlie_common::FileId::new(1)),
                vlie_salsa::FqName::from_segments("test", &[name]),
            )
        };
        let from = owner("From");
        let to = owner("To");
        let param = |owner, nullability| {
            Type::new(db, TypeKind::TypeParam { owner, index: 0 }, nullability)
        };
        let signature = |owner| {
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([
                        param(owner, Nullability::Unknown),
                        param(owner, Nullability::Nullable),
                        param(owner, Nullability::NotNull),
                    ]),
                    ret: Type::new(
                        db,
                        TypeKind::Array(param(owner, Nullability::Unknown)),
                        Nullability::Unknown,
                    ),
                    suspend: false,
                },
                Nullability::NotNull,
            )
        };
        assert_eq!(
            rename_owner_type_params(db, from, to, 1, signature(from), None),
            signature(to)
        );
        assert_eq!(
            rename_owner_type_params(db, from, to, 0, signature(from), None),
            signature(from)
        );
        assert_eq!(
            substitute_owner_type_params(
                db,
                from,
                param(from, Nullability::Unknown),
                &[param(to, Nullability::NotNull)],
                None,
            ),
            param(to, Nullability::Unknown)
        );
    }

    fn utf8_cp(s: &str) -> Vec<u8> {
        let mut e = vec![1u8];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    }

    fn outer_class_bytes(internal_name: &str, signature: &str) -> Vec<u8> {
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 7];
        out.extend(utf8_cp(internal_name)); // #1
        out.extend([7, 0, 1]); // #2 Class
        out.extend(utf8_cp("java/lang/Object")); // #3
        out.extend([7, 0, 3]); // #4 Class
        out.extend(utf8_cp("Signature")); // #5
        out.extend(utf8_cp(signature)); // #6
        out.extend([0, 0x21, 0, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 1]);
        out.extend([0, 5, 0, 0, 0, 2, 0, 6]);
        out
    }

    fn inner_class_bytes(inner_internal: &str, outer_internal: &str, simple: &str) -> Vec<u8> {
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 9];
        out.extend(utf8_cp(inner_internal)); // #1
        out.extend([7, 0, 1]); // #2
        out.extend(utf8_cp("java/lang/Object")); // #3
        out.extend([7, 0, 3]); // #4
        out.extend(utf8_cp(outer_internal)); // #5
        out.extend([7, 0, 5]); // #6
        out.extend(utf8_cp(simple)); // #7
        out.extend(utf8_cp("InnerClasses")); // #8
        out.extend([0, 0x21, 0, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 1]);
        out.extend([0, 8, 0, 0, 0, 10, 0, 1, 0, 2, 0, 6, 0, 7, 0, 1]);
        out
    }

    fn write_class_dir(
        root: &Path,
        name: &str,
        classes: &[(&str, &[u8])],
        tag: u8,
    ) -> vlie_salsa::JarEntry {
        let dir = root.join(name);
        for (internal, bytes) in classes {
            let path = dir.join(format!("{internal}.class"));
            std::fs::create_dir_all(path.parent().expect("class file parent"))
                .expect("create class dir");
            std::fs::write(path, bytes).expect("write class file");
        }
        vlie_salsa::JarEntry::new(dir, [tag; 16])
    }

    #[test]
    fn enclosing_class_type_param_ignores_hidden_outer() {
        let dir = tempfile::tempdir().unwrap();
        let outer = outer_class_bytes("p/Outer", "<T:Ljava/lang/Object;>Ljava/lang/Object;");
        let inner = inner_class_bytes("p/Outer$Inner", "p/Outer", "Inner");

        let full_dir = write_class_dir(
            dir.path(),
            "full",
            &[("p/Outer", &outer), ("p/Outer$Inner", &inner)],
            1,
        );
        let orphan_dir = write_class_dir(dir.path(), "orphan", &[("p/Outer$Inner", &inner)], 2);

        let mut db = TestDb::new();
        let classpath =
            ClasspathInput::new(db.db(), Arc::from([full_dir.clone(), orphan_dir.clone()]));
        db.db_mut().set_classpath(classpath);
        let (_, full_file) = db.add_file_at("/w/full/Use.java", "class Use {}", Language::Java);
        let (_, orphan_file) = db.add_file_at("/w/orphan/Use.java", "class Use {}", Language::Java);
        db.seal_workspace();

        let id = |m: &str| CompilationId {
            module: m.into(),
            name: "main".into(),
        };
        let compilations = FileCompilations::new(
            db.db(),
            BTreeMap::from([(full_file, id("full")), (orphan_file, id("orphan"))]),
            BTreeMap::from([
                (
                    id("full"),
                    Compilation {
                        archives: Some(Arc::from([full_dir.path])),
                        ..Default::default()
                    },
                ),
                (
                    id("orphan"),
                    Compilation {
                        archives: Some(Arc::from([orphan_dir.path])),
                        ..Default::default()
                    },
                ),
            ]),
        );
        db.db_mut().set_file_compilations(compilations);

        let db = db.db();
        let full_view = ClassViewKey::of_file(db, full_file);
        let orphan_view = ClassViewKey::of_file(db, orphan_file);
        let outer_tid = resolve_type_id_in_view(db, full_view, "p", "Outer").unwrap();
        let inner_tid = declared_nested_type_id_in(db, full_view, outer_tid, "Inner").unwrap();

        assert_eq!(
            enclosing_class_type_param(db, full_view, inner_tid, "T", Nullability::NotNull),
            Some(Type::new(
                db,
                TypeKind::TypeParam {
                    owner: outer_tid,
                    index: 0,
                },
                Nullability::NotNull,
            ))
        );
        assert_eq!(
            enclosing_class_type_param(db, orphan_view, inner_tid, "T", Nullability::NotNull),
            None
        );
    }

    #[test]
    fn resolve_signature_type_ref_keeps_class_header_scope_separate_from_member_scope() {
        let (mut db, sf) = TestDb::single_java(
            "package p;\ninterface Node {}\nclass Graph<N extends Node> { static class Node {} }",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let fim = vlie_resolve::file_import_map(db, sf);
        let outer_node_tid = resolve_type_id_in_view(db, view, "p", "Node").expect("p.Node");
        let graph_tid = resolve_type_id_in_view(db, view, "p", "Graph").expect("p.Graph");
        let nested_node_tid =
            declared_nested_type_id_in(db, view, graph_tid, "Node").expect("p.Graph.Node");
        let node_ref = vlie_def::TypeRef::named([], vlie_def::Name::new("Node"));

        // Class-header scope (`own = Graph`, `enclosing = None`, JLS 6.3): must
        // resolve outer `p.Node`, NOT `p.Graph.Node`.
        let header_resolved = super::resolve_type_ref_with_type_params(
            db,
            &fim,
            &node_ref,
            &[("N", 0)],
            graph_tid,
            None,
        );
        assert!(
            matches!(header_resolved.kind(db), TypeKind::Applied { base, .. } if *base == outer_node_tid),
            "expected outer p.Node in class header, got {header_resolved:?}"
        );

        // Member scope (`enclosing = Some(Graph)`): sees `p.Graph.Node`.
        let method_tp_owner = vlie_salsa::TypeId::new(
            db,
            vlie_salsa::DeclOrigin::MethodTypeParams {
                file: sf.file_id(db),
                top_level: 1,
                nesting: Box::new([]),
                member_index: 0,
            },
            vlie_salsa::FqName::from_segments("p", &["Graph", "m"]),
        );
        let member_resolved = super::resolve_type_ref_with_type_params(
            db,
            &fim,
            &node_ref,
            &[("M", 0)],
            method_tp_owner,
            Some((&[("N", 0)], graph_tid)),
        );
        assert!(
            matches!(member_resolved.kind(db), TypeKind::Applied { base, .. } if *base == nested_node_tid),
            "expected p.Graph.Node in member scope, got {member_resolved:?}"
        );

        // Synthetic `DeclOrigin::Error` owner (such as `<ctor-subst>`): must
        // fall back to `enclosing` class scope for outer type parameters.
        let (mut kdb, ksf) =
            TestDb::single_kotlin("package p\nclass Outer<E> { inner class Inner<T>(val x: E) }");
        kdb.seal_workspace();
        let kdb = kdb.db();
        let kview = ClassViewKey::of_file(kdb, ksf.file_id(kdb));
        let kfim = vlie_resolve::file_import_map(kdb, ksf);
        let outer_tid = resolve_type_id_in_view(kdb, kview, "p", "Outer").expect("p.Outer");
        let inner_tid =
            declared_nested_type_id_in(kdb, kview, outer_tid, "Inner").expect("p.Outer.Inner");
        let ctor_owner = vlie_salsa::TypeId::new(
            kdb,
            vlie_salsa::DeclOrigin::Error,
            vlie_salsa::FqName::from_segments("p", &["Outer", "Inner", "<ctor-subst>"]),
        );
        let e_ref = vlie_def::TypeRef::named([], vlie_def::Name::new("E"));
        let e_resolved = super::resolve_type_ref_with_type_params(
            kdb,
            &kfim,
            &e_ref,
            &[("T", 0)],
            ctor_owner,
            Some((&[], inner_tid)),
        );
        assert!(
            matches!(e_resolved.kind(kdb), TypeKind::TypeParam { owner, index: 0, .. } if *owner == outer_tid),
            "expected Outer.E via enclosing inner class scope, got {e_resolved:?}"
        );

        let missing_ref = vlie_def::TypeRef::named([], vlie_def::Name::new("MissingNested"));
        let unresolved = super::resolve_type_ref_with_type_params(
            db,
            &fim,
            &missing_ref,
            &[("M", 0)],
            method_tp_owner,
            None,
        );
        assert!(
            matches!(unresolved.kind(db), TypeKind::Error),
            "MethodTypeParams owner must not act as lexical class scope: {unresolved:?}"
        );
    }

    #[test]
    fn wildcard_resolves_real_java_lang_object_when_present() {
        let mut db = TestDb::new();
        let _ = db.add_java("package java.lang;\npublic class Object {}");
        let (use_sf, use_file) = db.add_java("class Use {}");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, use_file);
        let fim = vlie_resolve::file_import_map(db, use_sf);
        let real_object = resolve_type_id_in_view(db, view, "java.lang", "Object")
            .expect("workspace java.lang.Object");
        let use_tid = resolve_type_id_in_view(db, view, "", "Use").expect("Use");
        let wildcard = vlie_def::TypeRef::Wildcard { bound: None };

        for resolved in [
            super::resolve_type_ref_impl(db, &fim, &wildcard),
            super::resolve_type_ref_with_owner(db, &fim, &wildcard, Some(use_tid)),
            super::resolve_type_ref_with_type_params(db, &fim, &wildcard, &[], use_tid, None),
        ] {
            assert!(
                matches!(resolved.kind(db), TypeKind::Applied { base, .. } if *base == real_object),
                "expected real java.lang.Object, got {resolved:?}"
            );
        }
    }

    #[test]
    fn map_owner_type_params_survives_deep_nesting() {
        let db = TestDb::new();
        let db = db.db();
        let owner = |name| {
            vlie_salsa::TypeId::new(
                db,
                vlie_salsa::DeclOrigin::Source(vlie_common::FileId::new(1)),
                vlie_salsa::FqName::from_segments("test", &[name]),
            )
        };
        let from = owner("From");
        let to = owner("To");
        let leaf = Type::new(
            db,
            TypeKind::TypeParam {
                owner: from,
                index: 0,
            },
            Nullability::NotNull,
        );
        let mut deep = leaf;
        for _ in 0..200 {
            deep = Type::new(db, TypeKind::Array(deep), Nullability::NotNull);
        }
        let int_ty = Type::new_primitive(db, vlie_types::PrimitiveType::Int);
        fn innermost<'db>(db: &'db dyn vlie_salsa::Db, mut ty: Type<'db>) -> Type<'db> {
            while let TypeKind::Array(elem) = ty.kind(db) {
                ty = *elem;
            }
            ty
        }
        let substituted = substitute_owner_type_params(db, from, deep, &[int_ty], None);
        assert!(matches!(substituted.kind(db), TypeKind::Array(_)));
        assert!(
            !substituted.has_type_param(db),
            "deep substitution past depth cap must not leak foreign TypeParam"
        );
        assert!(matches!(
            innermost(db, substituted).kind(db),
            TypeKind::Error
        ));

        let renamed = rename_owner_type_params(db, from, to, 1, deep, None);
        assert!(matches!(renamed.kind(db), TypeKind::Array(_)));
        assert!(
            !renamed.has_type_param(db),
            "deep renaming past depth cap must not leak foreign TypeParam"
        );
        assert!(matches!(innermost(db, renamed).kind(db), TypeKind::Error));
    }
}
