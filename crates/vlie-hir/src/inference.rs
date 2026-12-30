// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! HIR type inference result and compact immutable side tables (ADR-0774).

use vlie_common::Diagnostic;
use vlie_types::{Type, TypeKind};

use crate::{
    BindingId, DefId, ExprId, Facts, FunctionLoc, InnerClass, MemberId, NarrowTarget, Narrowing,
    PatId, ScopeIdx, SparseKey, SparseMap, SparseSet, ValueAliases,
};

/// Exact-fit dense table of inferred expression types (`4` bytes per slot).
///
/// Trailing `None` slots are trimmed before boxing so empty bodies allocate
/// nothing and populated bodies carry zero spare vector capacity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExprTypeMap<'db> {
    slots: Box<[Option<Type<'db>>]>,
}

impl<'db> Default for ExprTypeMap<'db> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<'db> ExprTypeMap<'db> {
    /// Returns an empty expression-type table with no heap allocation.
    #[inline]
    pub fn empty() -> Self {
        Self {
            slots: Box::new([]),
        }
    }

    /// Builds a trimmed, exact-fit table from an indexed slot vector.
    pub fn from_slots(mut slots: Vec<Option<Type<'db>>>) -> Self {
        while slots.last().is_some_and(Option::is_none) {
            slots.pop();
        }
        if slots.is_empty() {
            return Self::empty();
        }
        Self {
            slots: slots.into_boxed_slice(),
        }
    }

    /// Returns the inferred type of `id`, if recorded.
    #[inline]
    pub fn get(&self, id: ExprId<'db>) -> Option<Type<'db>> {
        self.slots
            .get(id.into_raw().into_u32() as usize)
            .copied()
            .flatten()
    }

    /// Iterates over every `(ExprId, Type)` that has a recorded type.
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = (ExprId<'db>, Type<'db>)> + '_ {
        self.slots.iter().enumerate().filter_map(|(i, ty)| {
            let ty = (*ty)?;
            let id = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(i as u32));
            Some((id, ty))
        })
    }

    /// Iterates over every recorded expression type.
    #[inline]
    pub fn values(&self) -> impl Iterator<Item = Type<'db>> + '_ {
        self.slots.iter().copied().flatten()
    }

    /// Returns `true` when no expression types are recorded.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}

/// The function or property body that supplies an expression's implicit type.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ImplicitReturnRead<'db> {
    pub function: FunctionLoc<'db>,
    /// Whether the expression reads a local a smart cast applies to, which
    /// gives the read a type of its own.
    pub smart_cast: bool,
}

/// The type arguments inference solved at one call.
#[derive(Clone, Debug, PartialEq)]
pub struct SolvedTypeArgs<'db> {
    /// The owner of the instantiated type parameters: the callee's own, or
    /// the class of an anonymous diamond creation.
    pub owner: vlie_salsa::TypeId<'db>,
    /// One argument per parameter, in declaration order. An argument
    /// inference couldn't decide is the error type.
    pub args: Box<[Type<'db>]>,
}

/// The kind of a Kotlin loop jump.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum LoopJump {
    /// Leave the loop.
    Break,
    /// Resume the loop at its next iteration.
    Continue,
}

/// A reachable jump from an inline argument into the enclosing loop's graph.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct NonLocalLoopJump<'db> {
    /// The source jump in the inner callback.
    pub source: ExprId<'db>,
    /// The loop the jump targets.
    pub target: ExprId<'db>,
    /// Whether the jump leaves the loop or enters its next iteration.
    pub kind: LoopJump,
}

/// A generated schema column's original declaration. The first interpreter
/// records the name expression; a derived schema refers to its source member.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SchemaColumnSource<'db> {
    /// The name expression in the producing body's arena.
    Expression(ExprId<'db>),
    /// The original column of an existing schema.
    Column(MemberId<'db>),
}

/// The navigation facts of one compiler-plugin-produced schema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaSources<'db> {
    /// The schema declared at the call's occurrence.
    pub schema: vlie_salsa::TypeId<'db>,
    /// The original source of each ordered column.
    pub columns: Box<[SchemaColumnSource<'db>]>,
}

/// Rare side tables boxed behind `Option<Box<InferenceExtras<'db>>>` so bodies
/// without method references, constructors, type refs, anonymous classes, or
/// record patterns pay 8 bytes inline and zero heap allocations (ADR-0774).
#[derive(Clone, Default, PartialEq)]
pub struct InferenceExtras<'db> {
    /// Source expressions and originating columns of generated schemas.
    pub schema_sources: SparseMap<ExprId<'db>, SchemaSources<'db>>,
    /// A Kotlin untyped integer constant's concrete contextual type, when
    /// it differs from the constant's default standalone type.
    pub contextual_integer_types: SparseMap<ExprId<'db>, Type<'db>>,
    /// The selected dispatch receiver type for Kotlin non-static member calls,
    /// property/field accesses, and member extensions (explicit or implicit).
    pub dispatch_receiver_types: SparseMap<ExprId<'db>, Type<'db>>,
    /// The type arguments inferred for each generic call, with the owner of
    /// the type parameters they instantiate.
    pub method_type_args: SparseMap<ExprId<'db>, SolvedTypeArgs<'db>>,
    /// Overload candidates of calls without a uniquely selected overload.
    pub call_candidates: SparseMap<ExprId<'db>, Box<[DefId<'db>]>>,
    /// Method reference expression resolutions.
    pub method_ref_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
    /// The constructor a Java creation or explicit constructor invocation,
    /// or a Kotlin constructor call, invokes when overload selection picks one.
    pub constructor_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
    /// The constructor a Kotlin superclass or `this(...)` call runs on the
    /// instance under construction, when overload selection picks one. It
    /// creates nothing, so it is no [`InferenceExtras::constructor_resolutions`]
    /// entry.
    pub delegated_constructors: SparseMap<ExprId<'db>, DefId<'db>>,
    /// Resolved types of explicit type references, sorted by [`TypeRefSource`].
    pub type_ref_resolutions: Box<[(TypeRefSource<'db>, Type<'db>)]>,
    /// The type each expression that names a type names (ADR-0762): a bare
    /// type name, each type segment of a qualified one, `JsonFormat.Shape`
    /// in `JsonFormat.Shape.ARRAY`, and the type of a class literal.
    pub type_names: SparseMap<ExprId<'db>, TypeName<'db>>,
    /// Call expressions structurally resolved to the function that contains
    /// them — the self-recursion fact `KRecursionInInline` (K11001) and
    /// `KTailRecursionInTry` (K11010) both key off.
    pub self_recursive_calls: SparseSet<ExprId<'db>>,
    /// The Java locals final because a processor plugin names their written
    /// type as a final inferred local, Lombok's `val`, which flow checks as
    /// it checks a `final` declaration (ADR-0688, REQ-1496).
    pub final_bindings: SparseSet<BindingId<'db>>,
    /// The type of the record component each nested pattern of a Java
    /// record pattern matches, keyed by the nested pattern, for a record
    /// pattern whose record and arity resolve.
    pub record_component_types: SparseMap<PatId<'db>, Type<'db>>,
    /// The checked exceptions the creation of each anonymous class of the
    /// body may throw where it is written, by the class's index in
    /// `Body.anonymous_classes` (JLS 11.2.3, 15.9.5.1).
    pub anonymous_creation_throws: SparseMap<u32, Option<Box<[vlie_salsa::TypeId<'db>]>>>,
    /// The class type a Java anonymous class creation of the body gives its
    /// class as its supertype where only inference knows it, by the class's
    /// index in `Body.anonymous_classes` (JLS 15.9.3, 15.9.5).
    pub anonymous_supertypes: SparseMap<u32, Type<'db>>,
    /// The Java lambdas and method references of the body whose target type
    /// is serializable (filled only where the `serial` lint can report).
    pub serializable_functions: SparseSet<ExprId<'db>>,
    /// The Kotlin reads of a name whose type a smart cast narrows at that
    /// read. A cast that is impossible, or that tells the type nothing new,
    /// is none.
    pub smart_casts: SparseSet<ExprId<'db>>,
    /// The local each Kotlin call of a local value names, `g()` or
    /// `x.block()`. Such a call has no expression for its callee, and
    /// `call_resolutions` holds functions and members alone.
    pub value_callees: SparseMap<ExprId<'db>, DefId<'db>>,
    /// The Kotlin function and property bodies whose omitted types the walk
    /// reads, each once, sorted by interned id.
    pub implicit_returns_read: Box<[FunctionLoc<'db>]>,
    /// The Kotlin expressions that read an omitted type, keyed by expression.
    /// Each records the function or property body that supplies the type for
    /// a call, operator, callable reference, property read, or propagated local read.
    pub implicit_return_calls: SparseMap<ExprId<'db>, ImplicitReturnRead<'db>>,
    /// The operator each Kotlin compound assignment selects, keyed by the
    /// assignment, for one whose selection is decided. A plain assignment
    /// that a compiler plugin turns into a call of its assignment operator is
    /// here too.
    pub compound_assign_operators: SparseMap<ExprId<'db>, CompoundAssignOperator>,
    /// Grounded types stored by candidate capturing writes and writes in
    /// Kotlin member bodies.
    pub assignment_value_types: SparseMap<ExprId<'db>, Type<'db>>,
    /// Grounded values of this body's capturing writes, keyed by their
    /// performing body and expression, including member bodies.
    pub capture_value_types: Box<[(FunctionLoc<'db>, ExprId<'db>, Type<'db>)]>,
    /// All in-place classifications for the capture scan, including optional
    /// and unknown invocation counts.
    pub capture_in_place_closures: SparseSet<ExprId<'db>>,
    /// The body has candidate writes from a closure to one of its locals.
    pub has_capture_candidates: bool,
    /// What data flow rules out for the subject of each Kotlin `when`, keyed
    /// by the `when`: the types its tests excluded and the values it
    /// compared unequal to before the first entry.
    pub ruled_out: SparseMap<ExprId<'db>, Box<[crate::Narrowing<'db>]>>,
    /// The function each Kotlin operator calls whose result isn't the
    /// expression's type: the `compareTo` of a comparison, the `inc` or `dec`
    /// of an increment or a decrement, the function a compound assignment
    /// selects, and the `set` of an indexed assignment, keyed by the indexed
    /// target. It also holds the `provideDelegate`, `getValue` and `setValue`
    /// of a delegated property, keyed by the delegate expression, and the
    /// `invoke` that a call naming a value reaches. An operator typed as the
    /// call it stands for is in [`InferenceResult::call_resolutions`].
    /// Sorted by expression, which can call several functions.
    pub operator_resolutions: Box<[(ExprId<'db>, DefId<'db>)]>,
    /// The Java setter each Kotlin `++`, `--` or compound assignment that
    /// writes back calls, keyed by the property it targets. The target's own
    /// call resolution is the getter the write reads first.
    pub update_setters: SparseMap<ExprId<'db>, DefId<'db>>,
    /// The Kotlin calls of the value of a Java getter's property,
    /// `r.callback(1)`, whose call resolution is the getter.
    pub java_property_calls: SparseSet<ExprId<'db>>,
    /// Type-dependent coverage of Kotlin `when` subjects.
    pub when_coverage: SparseMap<ExprId<'db>, crate::flow::WhenCoverage>,
    /// Java switches whose type or written labels require exhaustiveness.
    pub java_exhaustive_switches: SparseSet<ExprId<'db>>,
    /// Expressions whose typed value has no normal continuation. Structural
    /// jumps own their own edges independently of this type-dependent set.
    pub dead_normal_exits: SparseSet<ExprId<'db>>,
    /// The resolved cardinality of each explicit calls-in-place contract.
    pub lambda_invocations: SparseMap<ExprId<'db>, vlie_def::InvocationKind>,
    /// Non-local Kotlin loop exits reached from a lambda, keyed by the
    /// crossed literals, each of which passes the jump to its parent.
    pub nonlocal_loop_jumps: SparseMap<ExprId<'db>, Box<[NonLocalLoopJump<'db>]>>,
    /// The receiver of each Kotlin function literal that has one, by the
    /// scope of the literal's body, together with its effective label (explicit
    /// `label@`, local function name, or enclosing call name). A member of a
    /// class declared inside the literal has it for a receiver too, and
    /// completion offers its members.
    pub lambda_receivers: SparseMap<ScopeIdx<'db>, LambdaReceiverEntry<'db>>,
    /// The Kotlin lambdas that give no value: their function type, or the
    /// method of the interface they convert to, returns `Unit` or `void`.
    pub discarded_lambda_values: SparseSet<ExprId<'db>>,
    /// The type of the implicit parameter `it` of each Kotlin lambda
    /// converted to a functional interface, whose own type, the interface,
    /// doesn't say it as a function type does.
    pub converted_lambda_params: SparseMap<ExprId<'db>, Type<'db>>,
    /// The smart casts in force where a Kotlin body declares each of its
    /// classes that has any, which its members' bodies start from.
    pub class_facts: Box<[(InnerClass, Facts<'db>)]>,
    /// Value identities in force where each Kotlin class is declared.
    pub class_aliases: Box<[(InnerClass, ValueAliases<'db>)]>,
    /// The implicit name-read result and ordered dotted-call candidates
    /// at each Kotlin class declaration surrounded by a parameterless lambda.
    pub class_implicit_params: Box<[(InnerClass, ClassImplicitParams<'db>)]>,
}

/// The implicit parameter `it` of the Kotlin lambdas written without a
/// parameter list around a place.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ImplicitParam<'db> {
    /// A lambda whose target takes one parameter names it `it`, and it has
    /// this type.
    Typed(Type<'db>),
    /// No target gives a lambda one parameter, so `it` is no lambda's.
    Absent,
    /// The target of a lambda isn't known, so `it` may be its parameter.
    Unknown,
}

/// A lexical candidate of `it` captured at a class declaration. Binding
/// identities refer to their declaring bodies; implicit types are narrowed
/// at the capture site.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum CapturedIt<'db> {
    /// A declared local or parameter.
    Binding {
        /// The body declaring the local.
        owner: FunctionLoc<'db>,
        /// The binding ID in that body.
        binding: BindingId<'db>,
    },
    /// An implicit parameter, with whether ordinary name reads select it.
    Parameter {
        /// The parameter's type at the capture site.
        param: ImplicitParam<'db>,
        /// Whether a simple name read selects this parameter.
        read: bool,
    },
}

/// The name-read result and ordered dotted-call candidates visible where a
/// class is declared. Each implicit parameter owns its captured type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassImplicitParams<'db> {
    /// The implicit parameter visible to a simple name read, if any.
    pub read: ImplicitParam<'db>,
    /// All lexical candidates for dotted calls, nearest first.
    pub calls: Box<[CapturedIt<'db>]>,
}

/// The solved receiver type and effective label of one Kotlin function literal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LambdaReceiverEntry<'db> {
    /// The solved receiver type.
    pub ty: Type<'db>,
    /// The label `this@label` names this receiver by: an explicit `label@`, a
    /// local function's name, or the enclosing call's name.
    pub label: Option<smol_str::SmolStr>,
}

/// The operator a Kotlin compound assignment `a op= b` selects (Kotlin
/// specification, "Compound assignments").
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum CompoundAssignOperator {
    /// The assignment operator, `a.plusAssign(b)`: it mutates the value `a`
    /// holds and writes nothing to `a`.
    Assign,
    /// The value operator, `a = a.plus(b)`: it writes a new value to `a`.
    Value,
}

impl<'db> InferenceExtras<'db> {
    /// Returns `true` when there are no rare tables or capture candidates.
    pub fn is_empty(&self) -> bool {
        self.schema_sources.is_empty()
            && self.contextual_integer_types.is_empty()
            && self.dispatch_receiver_types.is_empty()
            && self.method_type_args.is_empty()
            && self.call_candidates.is_empty()
            && self.method_ref_resolutions.is_empty()
            && self.constructor_resolutions.is_empty()
            && self.delegated_constructors.is_empty()
            && self.type_ref_resolutions.is_empty()
            && self.type_names.is_empty()
            && self.self_recursive_calls.is_empty()
            && self.final_bindings.is_empty()
            && self.record_component_types.is_empty()
            && self.anonymous_creation_throws.is_empty()
            && self.anonymous_supertypes.is_empty()
            && self.serializable_functions.is_empty()
            && self.smart_casts.is_empty()
            && self.value_callees.is_empty()
            && self.implicit_returns_read.is_empty()
            && self.implicit_return_calls.is_empty()
            && self.compound_assign_operators.is_empty()
            && self.assignment_value_types.is_empty()
            && self.capture_value_types.is_empty()
            && self.capture_in_place_closures.is_empty()
            && !self.has_capture_candidates
            && self.ruled_out.is_empty()
            && self.operator_resolutions.is_empty()
            && self.update_setters.is_empty()
            && self.java_property_calls.is_empty()
            && self.when_coverage.is_empty()
            && self.java_exhaustive_switches.is_empty()
            && self.dead_normal_exits.is_empty()
            && self.lambda_invocations.is_empty()
            && self.nonlocal_loop_jumps.is_empty()
            && self.lambda_receivers.is_empty()
            && self.discarded_lambda_values.is_empty()
            && self.converted_lambda_params.is_empty()
            && self.class_facts.is_empty()
            && self.class_aliases.is_empty()
            && self.class_implicit_params.is_empty()
    }
}

/// Immutable per-function type inference side tables (ADR-0312, ADR-0774).
#[derive(Clone, PartialEq)]
pub struct InferenceResult<'db> {
    /// Inferred types of expressions in the body.
    pub expr_types: ExprTypeMap<'db>,
    /// Resolved call targets.
    pub call_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
    /// Resolved path targets.
    pub path_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
    /// Resolved field access targets.
    pub field_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
    /// The type inferred for each local of the body, so a body that captures
    /// one (e.g. an anonymous class's method) reads it from the declaring body.
    pub binding_types: SparseMap<BindingId<'db>, Type<'db>>,
    /// Diagnostics in the body's coordinate system. Related locations
    /// retain their own file coordinates. Use `diagnostics_at` at the
    /// file boundary.
    pub diagnostics: Box<[Diagnostic]>,
    extras: Option<Box<InferenceExtras<'db>>>,
}

impl<'db> InferenceResult<'db> {
    /// Diagnostics materialized at the current file position of this body.
    pub fn diagnostics_at(
        &self,
        body_base: rowan::TextSize,
    ) -> impl Iterator<Item = Diagnostic> + '_ {
        self.diagnostics
            .iter()
            .cloned()
            .map(move |d| crate::diagnostic_at(d, body_base))
    }

    /// Returns an empty `InferenceResult` with zero heap allocations.
    pub fn empty() -> Self {
        Self {
            expr_types: ExprTypeMap::empty(),
            call_resolutions: SparseMap::empty(),
            path_resolutions: SparseMap::empty(),
            field_resolutions: SparseMap::empty(),
            binding_types: SparseMap::empty(),
            diagnostics: Box::new([]),
            extras: None,
        }
    }

    /// Constructs a compact `InferenceResult`, dropping `extras` when all rare
    /// side tables are empty.
    pub fn new(
        expr_types: ExprTypeMap<'db>,
        call_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
        path_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
        field_resolutions: SparseMap<ExprId<'db>, DefId<'db>>,
        binding_types: SparseMap<BindingId<'db>, Type<'db>>,
        diagnostics: Vec<Diagnostic>,
        extras: InferenceExtras<'db>,
    ) -> Self {
        Self {
            expr_types,
            call_resolutions,
            path_resolutions,
            field_resolutions,
            binding_types,
            diagnostics: diagnostics.into_boxed_slice(),
            extras: (!extras.is_empty()).then(|| Box::new(extras)),
        }
    }

    /// Returns whether the boxed [`InferenceExtras`] allocation is present.
    #[inline]
    pub fn has_extras(&self) -> bool {
        self.extras.is_some()
    }

    /// Column navigation facts for the schema declared by `call`.
    pub fn schema_sources(&self, call: ExprId<'db>) -> Option<&SchemaSources<'db>> {
        self.extras.as_ref()?.schema_sources.get(call)
    }

    /// The concrete integer type the context gives an untyped Kotlin
    /// constant, when it differs from its standalone type.
    pub fn contextual_integer_type(&self, expr: ExprId<'db>) -> Option<Type<'db>> {
        self.extras
            .as_deref()?
            .contextual_integer_types
            .get(expr)
            .copied()
    }

    /// The selected dispatch receiver type for a Kotlin instance member call,
    /// property/field access, or member extension.
    pub fn dispatch_receiver_type(&self, expr: ExprId<'db>) -> Option<Type<'db>> {
        self.extras
            .as_deref()?
            .dispatch_receiver_types
            .get(expr)
            .copied()
    }

    /// Returns the type arguments inferred for the generic call `expr`.
    /// Check [`SolvedTypeArgs::owner`] before substituting them.
    #[inline]
    pub fn method_type_args(&self, expr: ExprId<'db>) -> Option<&SolvedTypeArgs<'db>> {
        self.extras.as_deref()?.method_type_args.get(expr)
    }

    /// Returns overload candidates when selection could not choose one.
    pub fn call_candidates(&self, expr: ExprId<'db>) -> &[DefId<'db>] {
        self.extras
            .as_deref()
            .and_then(|extras| extras.call_candidates.get(expr))
            .map_or(&[], Box::as_ref)
    }

    /// Returns the resolved target of method reference `expr`, if any.
    #[inline]
    pub fn method_ref_resolution(&self, expr: ExprId<'db>) -> Option<&DefId<'db>> {
        self.extras.as_deref()?.method_ref_resolutions.get(expr)
    }

    /// Returns the slice of all resolved method reference `(ExprId, DefId)` pairs.
    #[inline]
    pub fn method_ref_resolutions(&self) -> &[(ExprId<'db>, DefId<'db>)] {
        self.extras
            .as_deref()
            .map_or(&[], |e| e.method_ref_resolutions.as_slice())
    }

    /// Returns the resolved constructor for `expr`, if any.
    #[inline]
    pub fn constructor_resolution(&self, expr: ExprId<'db>) -> Option<&DefId<'db>> {
        self.extras.as_deref()?.constructor_resolutions.get(expr)
    }

    /// Returns the slice of all resolved constructor `(ExprId, DefId)` pairs.
    #[inline]
    pub fn constructor_resolutions(&self) -> &[(ExprId<'db>, DefId<'db>)] {
        self.extras
            .as_deref()
            .map_or(&[], |e| e.constructor_resolutions.as_slice())
    }

    /// Returns the resolved type for an explicit type reference source, if any.
    #[inline]
    pub fn type_ref_resolution(&self, src: &TypeRefSource<'db>) -> Option<Type<'db>> {
        let entries = &self.extras.as_deref()?.type_ref_resolutions;
        let needle = src.sort_key();
        entries
            .binary_search_by_key(&needle, |(k, _)| k.sort_key())
            .ok()
            .map(|idx| entries[idx].1)
    }

    /// Returns the [`TypeName`] recorded for `expr`, if any.
    #[inline]
    pub fn type_name(&self, expr: ExprId<'db>) -> Option<TypeName<'db>> {
        self.extras.as_deref()?.type_names.get(expr).copied()
    }

    /// The type `expr` stands for when the expression is a type name and
    /// not a value, as `P.Kind` is in `P.Kind.INT`. A class literal is a
    /// value, so it stands for no type.
    #[inline]
    pub fn named_type(&self, expr: ExprId<'db>) -> Option<vlie_salsa::TypeId<'db>> {
        match self.type_name(expr)? {
            TypeName::Type(tid) => Some(tid),
            TypeName::ClassLiteral(_) => None,
        }
    }

    /// Returns `true` if `expr` is a direct self-recursive call.
    #[inline]
    pub fn is_self_recursive_call(&self, expr: ExprId<'db>) -> bool {
        self.extras
            .as_deref()
            .is_some_and(|e| e.self_recursive_calls.contains(expr))
    }

    /// Returns `true` if `binding` is marked final by an extension plugin.
    #[inline]
    pub fn is_final_binding(&self, binding: BindingId<'db>) -> bool {
        self.extras
            .as_deref()
            .is_some_and(|e| e.final_bindings.contains(binding))
    }

    /// Returns the record component type matched by nested pattern `pat`, if any.
    #[inline]
    pub fn record_component_type(&self, pat: PatId<'db>) -> Option<Type<'db>> {
        self.extras
            .as_deref()?
            .record_component_types
            .get(pat)
            .copied()
    }

    /// Returns the checked exceptions recorded at anonymous class creation
    /// `anon_idx`: `None` if unrecorded, `Some(None)` if unknown, or
    /// `Some(Some(slice))` when known.
    #[inline]
    pub fn anonymous_creation_throws(
        &self,
        anon_idx: u32,
    ) -> Option<Option<&[vlie_salsa::TypeId<'db>]>> {
        self.extras
            .as_deref()?
            .anonymous_creation_throws
            .get(anon_idx)
            .map(|opt| opt.as_deref())
    }

    /// Returns the smart casts in force where the body declares `class`.
    #[inline]
    pub fn class_facts(&self, class: InnerClass) -> &[(NarrowTarget<'db>, Narrowing<'db>)] {
        self.extras
            .as_deref()
            .and_then(|extras| extras.class_facts.iter().find(|(of, _)| *of == class))
            .map_or(&[], |(_, facts)| facts)
    }

    /// Returns the value aliases in force where the body declares `class`.
    pub fn class_aliases(&self, class: InnerClass) -> &[(NarrowTarget<'db>, NarrowTarget<'db>)] {
        self.extras.as_deref()
            .and_then(|extras| extras.class_aliases.iter().find(|(of, _)| *of == class))
            .map_or(&[], |(_, aliases)| aliases)
    }

    /// The name-read and dotted-call facts for `it` captured by `class`.
    pub fn class_implicit_params(&self, class: InnerClass) -> Option<&ClassImplicitParams<'db>> {
        self.extras
            .as_deref()?
            .class_implicit_params
            .iter()
            .find(|(of, _)| *of == class)
            .map(|(_, params)| params)
    }

    /// Returns the inferred supertype of anonymous class `anon_idx`, if any.
    #[inline]
    pub fn anonymous_supertype(&self, anon_idx: u32) -> Option<Type<'db>> {
        self.extras
            .as_deref()?
            .anonymous_supertypes
            .get(anon_idx)
            .copied()
    }

    /// Returns the sorted slice of lambda/method-reference expressions whose
    /// target type is serializable.
    #[inline]
    pub fn serializable_functions(&self) -> &[ExprId<'db>] {
        self.extras
            .as_deref()
            .map_or(&[], |e| e.serializable_functions.as_slice())
    }

    /// Returns the sorted slice of reads whose type a smart cast narrows
    /// (see [`InferenceExtras::smart_casts`]).
    #[inline]
    pub fn smart_casts(&self) -> &[ExprId<'db>] {
        self.extras
            .as_deref()
            .map_or(&[], |e| e.smart_casts.as_slice())
    }

    /// Returns the constructor the superclass or `this(...)` call `expr`
    /// runs, if selection picked one (see
    /// [`InferenceExtras::delegated_constructors`]).
    #[inline]
    pub fn delegated_constructor(&self, expr: ExprId<'db>) -> Option<&DefId<'db>> {
        self.extras.as_deref()?.delegated_constructors.get(expr)
    }

    /// Returns the local whose value the call `expr` calls, if it calls one.
    #[inline]
    pub fn value_callee(&self, expr: ExprId<'db>) -> Option<&DefId<'db>> {
        self.extras.as_deref()?.value_callees.get(expr)
    }

    /// The Kotlin function and property bodies whose omitted types the walk
    /// reads, each once (see [`InferenceExtras::implicit_returns_read`]).
    #[inline]
    pub fn implicit_returns_read(&self) -> &[FunctionLoc<'db>] {
        self.extras
            .as_deref()
            .map_or(&[], |e| &e.implicit_returns_read[..])
    }

    /// The Kotlin expressions that read an omitted type and the bodies that
    /// supply those types, in ascending expression order (see
    /// [`InferenceExtras::implicit_return_calls`]).
    pub fn implicit_return_calls(
        &self,
    ) -> impl Iterator<Item = (ExprId<'db>, ImplicitReturnRead<'db>)> + '_ {
        self.extras
            .as_deref()
            .into_iter()
            .flat_map(|e| e.implicit_return_calls.iter().map(|(call, f)| (call, *f)))
    }

    /// The implicit function or property type this expression reads.
    pub fn implicit_return_read(&self, expr: ExprId<'db>) -> Option<ImplicitReturnRead<'db>> {
        self.extras
            .as_deref()
            .and_then(|extras| extras.implicit_return_calls.get(expr).copied())
    }

    /// Attach type-dependent match decisions before publishing inference.
    pub fn with_match_flow(mut self, when_coverage: Vec<(ExprId<'db>, crate::flow::WhenCoverage)>, java_exhaustive_switches: Vec<ExprId<'db>>) -> Self {
        if !when_coverage.is_empty() || !java_exhaustive_switches.is_empty() {
            let extras = self.extras.get_or_insert_with(Default::default);
            extras.when_coverage = SparseMap::from_entries(when_coverage);
            extras.java_exhaustive_switches = SparseSet::from_keys(java_exhaustive_switches);
        }
        self
    }

    /// The Kotlin subject coverage inferred for this body.
    pub fn when_coverage(&self) -> &[(ExprId<'db>, crate::flow::WhenCoverage)] {
        self.extras.as_deref().map_or(&[], |extras| extras.when_coverage.as_slice())
    }

    /// The Java switches with no possible default bypass by their type.
    pub fn java_exhaustive_switches(&self) -> &[ExprId<'db>] {
        self.extras.as_deref().map_or(&[], |extras| extras.java_exhaustive_switches.as_slice())
    }

    /// The expression exits that type inference proves dead.
    pub fn dead_normal_exits(&self) -> &[ExprId<'db>] {
        self.extras.as_deref().map_or(&[], |extras| extras.dead_normal_exits.as_slice())
    }

    /// Whether a `callsInPlace` contract runs the lambda `lambda` at least
    /// once before the call it is passed to completes.
    #[inline]
    pub fn is_called_in_place(&self, lambda: ExprId<'db>) -> bool {
        self.extras
            .as_deref()
            .is_some_and(|extras| matches!(extras.lambda_invocations.get(lambda), Some(vlie_def::InvocationKind::ExactlyOnce | vlie_def::InvocationKind::AtLeastOnce)))
    }

    /// The invocation bound of a function literal, where the selected call
    /// supplies a calls-in-place contract.
    pub fn lambda_invocation(&self, lambda: ExprId<'db>) -> Option<vlie_def::InvocationKind> {
        self.extras.as_deref()?.lambda_invocations.get(lambda).copied()
    }

    /// The outgoing edges of the typed stage at `point`. The original
    /// skeleton remains available unchanged. A Nothing value kills its
    /// normal edge, guaranteed calls kill the bypass edge of their lambda,
    /// and repeated invocations add a back edge to the lambda body.
    pub fn typed_successors(
        &self,
        skeleton: &crate::flow::FlowSkeleton<'db>,
        point: crate::flow::FlowPoint<'db>,
    ) -> smallvec::SmallVec<[crate::flow::FlowEdge<'db>; 3]> {
        use crate::{HirNode, flow::{FlowEdge, FlowEdgeKind as Edge, FlowPoint}};
        let dead_exit = matches!(point, FlowPoint::Exit(HirNode::Expr(expr)) if self.dead_normal_exits().binary_search_by_key(&expr.into_raw().into_u32(), |id| id.into_raw().into_u32()).is_ok());
        let mut edges = smallvec::SmallVec::new();
        for &edge in skeleton.successors(point) {
            let mut typed = edge;
            if dead_exit && matches!(edge.kind, Edge::Normal | Edge::Branch | Edge::Back | Edge::LambdaExit | Edge::Finally) {
                typed.kind = Edge::Dead;
            }
            if edge.kind == Edge::Branch
                && let FlowPoint::Exit(HirNode::Expr(target)) = edge.target
                && (self.java_exhaustive_switches().contains(&target)
                    || self.when_coverage().iter().any(|&(id, coverage)| id == target && coverage == crate::flow::WhenCoverage::Exhaustive))
            {
                typed.kind = Edge::Dead;
            }
            if let FlowPoint::Enter(HirNode::Expr(lambda)) = point
                && edge.target == FlowPoint::Exit(HirNode::Expr(lambda))
                && edge.kind == Edge::Normal
                && self.is_called_in_place(lambda)
            {
                typed.kind = Edge::Dead;
            }
            edges.push(typed);
            if let (FlowPoint::Exit(HirNode::Expr(body)), FlowPoint::Exit(HirNode::Expr(lambda))) = (point, edge.target)
                && typed.kind == Edge::LambdaExit
                && (self.lambda_invocation(lambda) == Some(vlie_def::InvocationKind::AtLeastOnce)
                    || (self.lambda_invocation(lambda).is_none() && self.capture_in_place_closures().contains(&lambda)))
            {
                edges.push(FlowEdge { target: FlowPoint::Enter(HirNode::Expr(body)), kind: Edge::Back });
            }
        }
        edges
    }

    /// Reachable Kotlin jumps that cross this literal into its enclosing CFG.
    pub fn nonlocal_loop_jumps(&self, lambda: ExprId<'db>) -> &[NonLocalLoopJump<'db>] {
        self.extras
            .as_ref()
            .and_then(|extras| extras.nonlocal_loop_jumps.get(lambda))
            .map_or(&[], |jumps| jumps.as_ref())
    }

    /// The value written by a candidate capturing assignment or an update
    /// in a member body, when inference resolves that value.
    pub fn assignment_value_type(&self, expr: ExprId<'db>) -> Option<Type<'db>> {
        self.extras
            .as_deref()?
            .assignment_value_types
            .get(expr)
            .copied()
    }

    /// Whether a member revalidation sees the same lexical types, facts and
    /// local assignment values in these two results.
    pub fn same_capture_environment(&self, other: &Self) -> bool {
        self.binding_types == other.binding_types
            && self.capture_in_place_closures() == other.capture_in_place_closures()
            && self.extras.as_deref().map_or(&[][..], |e| &e.class_facts)
                == other.extras.as_deref().map_or(&[][..], |e| &e.class_facts)
            && self.extras.as_deref().map_or(&[][..], |e| &e.class_aliases)
                == other.extras.as_deref().map_or(&[][..], |e| &e.class_aliases)
            && self
                .extras
                .as_deref()
                .map_or(&[][..], |e| &e.class_implicit_params)
                == other
                    .extras
                    .as_deref()
                    .map_or(&[][..], |e| &e.class_implicit_params)
            && self
                .extras
                .as_deref()
                .map_or(&[][..], |e| e.assignment_value_types.as_slice())
                == other
                    .extras
                    .as_deref()
                    .map_or(&[][..], |e| e.assignment_value_types.as_slice())
    }

    /// Grounded values of capturing writes, including writes in member bodies.
    pub fn capture_value_types(&self) -> &[(FunctionLoc<'db>, ExprId<'db>, Type<'db>)] {
        self.extras
            .as_deref()
            .map_or(&[], |extras| &extras.capture_value_types)
    }

    /// The declaring body's in-place classifications used for capture reads.
    pub fn capture_in_place_closures(&self) -> &[ExprId<'db>] {
        self.extras
            .as_deref()
            .map_or(&[], |extras| extras.capture_in_place_closures.as_slice())
    }

    /// Whether the body has candidate capturing writes.
    pub fn has_capture_candidates(&self) -> bool {
        self.extras
            .as_deref()
            .is_some_and(|extras| extras.has_capture_candidates)
    }

    /// The operator selected for `expr`, when inference can determine one.
    #[inline]
    pub fn compound_assign_operator(&self, expr: ExprId<'db>) -> Option<CompoundAssignOperator> {
        self.extras
            .as_deref()
            .and_then(|extras| extras.compound_assign_operators.get(expr).copied())
    }

    /// What data flow rules out for the subject of the `when` `expr` (see
    /// [`InferenceExtras::ruled_out`]).
    #[inline]
    pub fn ruled_out(&self, expr: ExprId<'db>) -> &[crate::Narrowing<'db>] {
        self.extras
            .as_deref()
            .and_then(|extras| extras.ruled_out.get(expr))
            .map_or(&[], |facts| facts.as_ref())
    }

    /// Whether the Kotlin lambda `lambda` gives no value (see
    /// [`InferenceExtras::discarded_lambda_values`]).
    #[inline]
    pub fn discards_lambda_value(&self, lambda: ExprId<'db>) -> bool {
        self.extras
            .as_deref()
            .is_some_and(|extras| extras.discarded_lambda_values.contains(lambda))
    }

    /// The type of the implicit parameter `it` of the Kotlin lambda `lambda`,
    /// whether it is a function or converts to a functional interface. `None`
    /// for a lambda whose type is a function of no parameter or of several.
    pub fn implicit_lambda_param(
        &self,
        lambda: ExprId<'db>,
        db: &'db dyn vlie_salsa::Db,
    ) -> Option<Type<'db>> {
        if let TypeKind::Function { params, .. } = self.expr_types.get(lambda)?.kind(db) {
            return match params[..] {
                [only] => Some(only),
                _ => None,
            };
        }
        let extras = self.extras.as_deref()?;
        extras.converted_lambda_params.get(lambda).copied()
    }

    /// Returns the functions the Kotlin expression `expr` calls by convention
    /// without taking its type from them (see
    /// [`InferenceExtras::operator_resolutions`]).
    pub fn operator_resolutions_of(&self, expr: ExprId<'db>) -> impl Iterator<Item = &DefId<'db>> {
        let all = self.operator_resolutions();
        let key = expr.key_u32();
        let start = all.partition_point(|(id, _)| id.key_u32() < key);
        all[start..]
            .iter()
            .take_while(move |(id, _)| *id == expr)
            .map(|(_, def)| def)
    }

    /// Returns every `(ExprId, DefId)` pair [`Self::operator_resolutions_of`]
    /// answers from, in ascending expression order.
    #[inline]
    pub fn operator_resolutions(&self) -> &[(ExprId<'db>, DefId<'db>)] {
        self.extras
            .as_deref()
            .map_or(&[], |e| &e.operator_resolutions)
    }

    /// The Java setter a Kotlin `++`, `--` or compound assignment calls
    /// through its target `expr` (see [`InferenceExtras::update_setters`]).
    #[inline]
    pub fn update_setter(&self, expr: ExprId<'db>) -> Option<&DefId<'db>> {
        self.extras
            .as_deref()
            .and_then(|extras| extras.update_setters.get(expr))
    }

    /// Whether the Kotlin call `expr` names the property of a Java getter
    /// and calls its value (see [`InferenceExtras::java_property_calls`]).
    #[inline]
    pub fn calls_java_property(&self, expr: ExprId<'db>) -> bool {
        self.extras
            .as_deref()
            .is_some_and(|extras| extras.java_property_calls.contains(expr))
    }

    /// The receiver of the function literal whose body's scope is `scope`
    /// (see [`InferenceExtras::lambda_receivers`]).
    #[inline]
    pub fn lambda_receiver(&self, scope: ScopeIdx<'db>) -> Option<Type<'db>> {
        self.extras
            .as_deref()
            .and_then(|extras| extras.lambda_receivers.get(scope).map(|entry| entry.ty))
    }

    /// The receiver and effective label of the function literal whose body's
    /// scope is `scope` (see [`InferenceExtras::lambda_receivers`]).
    #[inline]
    pub fn lambda_receiver_with_label(
        &self,
        scope: ScopeIdx<'db>,
    ) -> Option<(Type<'db>, Option<&str>)> {
        self.extras.as_deref().and_then(|extras| {
            extras
                .lambda_receivers
                .get(scope)
                .map(|entry| (entry.ty, entry.label.as_deref()))
        })
    }
}

/// The type an expression names, and how it names it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TypeName<'db> {
    /// The expression is the type's name, so it stands for the type.
    Type(vlie_salsa::TypeId<'db>),
    /// A class literal, `Foo.class`, whose value is the `Class` of the type
    /// its name names, the element type of an array class.
    ClassLiteral(vlie_salsa::TypeId<'db>),
}

impl<'db> TypeName<'db> {
    /// The type the name names.
    pub fn type_id(self) -> vlie_salsa::TypeId<'db> {
        match self {
            TypeName::Type(tid) | TypeName::ClassLiteral(tid) => tid,
        }
    }
}

/// The introducing expression of a resolved explicit type reference.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TypeRefSource<'db> {
    /// Type cast expression `(T) x`.
    Cast { expr: ExprId<'db> },
    /// Type test expression `x instanceof T` or `x is T`.
    TypeCheck { expr: ExprId<'db> },
    /// Class instance creation `new T(...)`.
    New { expr: ExprId<'db> },
    /// Array creation `new T[...]`.
    ArrayNew { expr: ExprId<'db> },
    /// Explicit lambda return type.
    LambdaReturn { expr: ExprId<'db> },
    /// Qualified static field access type qualifier.
    FieldAccess { expr: ExprId<'db> },
    /// Explicit type of a type-test or record pattern in a match arm.
    Pattern { pat: PatId<'db> },
    /// A Java class or interface qualifier of `Q.super` (whose expression
    /// type is the superclass or superinterface instead).
    SuperQualifier { expr: ExprId<'db> },
    /// A Java constructor reference's type qualifier, including a reference
    /// to an implicit default constructor that has no member index.
    ConstructorReference { expr: ExprId<'db> },
}

impl<'db> TypeRefSource<'db> {
    /// Deterministic `(discriminant, expr_raw_u32)` key for sorted storage.
    #[inline]
    pub fn sort_key(self) -> (u8, u32) {
        match self {
            Self::Cast { expr } => (0, expr.key_u32()),
            Self::TypeCheck { expr } => (1, expr.key_u32()),
            Self::New { expr } => (2, expr.key_u32()),
            Self::ArrayNew { expr } => (3, expr.key_u32()),
            Self::LambdaReturn { expr } => (4, expr.key_u32()),
            Self::FieldAccess { expr } => (5, expr.key_u32()),
            Self::Pattern { pat } => (6, pat.key_u32()),
            Self::SuperQualifier { expr } => (7, expr.key_u32()),
            Self::ConstructorReference { expr } => (8, expr.key_u32()),
        }
    }
}
