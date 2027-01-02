// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The facts that inference keeps for lowering, on request.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_hir_queries::{
    BindingId, Body, DefId, ExprId, FunctionLoc, InferenceResult, ScopeIdx, SolvedTypeArgs,
    SparseMap,
};
use vlie_salsa::{Db, DeclOrigin, FileId};
use vlie_type_model::{InferVarId, Type, TypeKind};
use vlie_type_relations::functional::SamRule;

use super::ReferenceSite;
use crate::context::{
    CallableRefMeta, Invocation, KotlinInvocationFact, LambdaReceiver, MemberKinds, ValidConversion,
};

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
    /// The selected method or constructor definition.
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

    /// The published coercions for one expression, in their recorded order.
    #[cfg(feature = "test-utils")]
    pub fn coercions_of(&self, expr: ExprId<'db>) -> impl Iterator<Item = Coercion<'db>> + '_ {
        self.coercions
            .iter()
            .filter(move |(at, _)| *at == expr)
            .map(|(_, coercion)| *coercion)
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
    pub body: &'a Body<'db>,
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
    let mut stack = vec![ty];
    let mut seen = FxHashSet::default();
    while let Some(part) = stack.pop() {
        if !part.has_error(db) || !seen.insert(part) {
            continue;
        }
        match part.kind(db) {
            TypeKind::Error => return true,
            TypeKind::Applied { base, .. }
                if matches!(base.origin_ref(db), DeclOrigin::Error)
                    && !vlie_declaration_index::is_kotlin_builtin(base.fqn_ref(db)) =>
            {
                return true;
            }
            kind => kind.for_each_part(|inner| stack.push(inner)),
        }
    }
    false
}
