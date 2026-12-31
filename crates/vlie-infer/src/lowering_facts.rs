// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Opt-in per-body lowering facts retained in the same inference pass.
//!
//! Default batch checking discards per-body tables that code generators,
//! converters, and IDE features need (invocations, varargs shapes,
//! assignment/functional/lambda targets, method-reference sites, lambda
//! receiver scopes, captured mutable locals, and applied coercions).
//! Requesting [`crate::body_lowering_facts`] or opting a file in via
//! `SourceFile::collect_lowering_facts` populates [`BodyLoweringFacts`]
//! alongside [`vlie_hir::InferenceResult`] in a single inference walk without
//! entering any Salsa fixpoint cycle.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_hir::{
    BindingId, DefId, DefKind, Expr, ExprId, FunctionLoc, InferenceResult, ScopeIdx,
    SolvedTypeArgs, SparseMap,
};
use vlie_salsa::{Db, FileId};
use vlie_types::{InferVarId, Nullability, PrimitiveType, Type, TypeKind};

use crate::context::{
    CallableRefMeta, Invocation, KotlinInvocationFact, LambdaReceiver, MemberKinds,
    ValidConversion, ground, member_def_id, substitute_owner_type_params,
};
use crate::subtype_checker::{
    FunctionalShape, SamDescriptorAdaptation, SamRule, SubtypeChecker, functional_shape,
};
use crate::walk::{ReferenceSite, substitute_solved_infer_vars};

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
    /// Grounded signatures of intrinsic operations without a declaration selection.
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
/// into [`extract_lowering_facts`].
pub(crate) struct LoweringFactsInput<'a, 'db> {
    pub(crate) db: &'db dyn Db,
    pub(crate) file: FileId,
    pub(crate) view: vlie_def::ClassViewKey<'db>,
    /// The conversion rule of the body's language and compiler.
    pub(crate) sam_rule: SamRule,
    pub(crate) body: &'a vlie_hir::Body<'db>,
    pub(crate) expr_types: &'a [Option<Type<'db>>],
    pub(crate) solved_postponed: &'a FxHashMap<InferVarId, Type<'db>>,
    pub(crate) members: &'a mut MemberKinds<'db>,
    pub(crate) method_type_args: &'a SparseMap<ExprId<'db>, SolvedTypeArgs<'db>>,
    pub(crate) java_invocations: FxHashMap<ExprId<'db>, Invocation<'db>>,
    pub(crate) kotlin_invocations: FxHashMap<ExprId<'db>, KotlinInvocationFact<'db>>,
    pub(crate) intrinsic_signatures: FxHashMap<ExprId<'db>, Type<'db>>,
    pub(crate) polymorphic_cast_targets: &'a FxHashMap<ExprId<'db>, Type<'db>>,
    pub(crate) assignment_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    pub(crate) functional_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    pub(crate) lambda_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    pub(crate) reference_sites: FxHashMap<ExprId<'db>, ReferenceSite<'db>>,
    pub(crate) raw_method_ref_qualifiers: &'a FxHashMap<ExprId<'db>, bool>,
    pub(crate) kotlin_callable_refs: FxHashMap<ExprId<'db>, CallableRefMeta>,
    pub(crate) kotlin_reference_sites: FxHashMap<ExprId<'db>, (Option<Type<'db>>, bool, SmolStr)>,
    pub(crate) lambda_receiver_scopes: &'a FxHashMap<ScopeIdx<'db>, LambdaReceiver<'db>>,
    pub(crate) implicit_lambda_labels: &'a FxHashMap<ExprId<'db>, SmolStr>,
    pub(crate) captured_mutable_locals: Box<[CapturedMutableLocal<'db>]>,
    pub(crate) valid_conversions: FxHashMap<ExprId<'db>, ValidConversion<'db>>,
    pub(crate) call_arg_targets: FxHashMap<ExprId<'db>, Vec<(ExprId<'db>, Type<'db>)>>,
    pub(crate) operator_targets: FxHashMap<ExprId<'db>, Type<'db>>,
    pub(crate) sam_conversions: FxHashMap<ExprId<'db>, (Type<'db>, Type<'db>)>,
    pub(crate) smart_casts: &'a FxHashSet<ExprId<'db>>,
    pub(crate) smart_cast_declared_types: FxHashMap<ExprId<'db>, (Type<'db>, Type<'db>)>,
    pub(crate) contextual_integer_types: &'a FxHashMap<ExprId<'db>, Type<'db>>,
    pub(crate) discarded_lambda_values: &'a [ExprId<'db>],
}

/// Extract grounded [`BodyLoweringFacts`] and validated coercions from the
/// inference tables collected during a single body walk.
pub(crate) fn extract_lowering_facts<'db>(
    input: LoweringFactsInput<'_, 'db>,
) -> BodyLoweringFacts<'db> {
    let LoweringFactsInput {
        db,
        file,
        view,
        sam_rule,
        body,
        expr_types,
        solved_postponed,
        members,
        method_type_args,
        java_invocations,
        kotlin_invocations,
        intrinsic_signatures,
        polymorphic_cast_targets,
        assignment_targets,
        functional_targets,
        lambda_targets,
        reference_sites,
        raw_method_ref_qualifiers,
        kotlin_callable_refs,
        kotlin_reference_sites,
        lambda_receiver_scopes,
        implicit_lambda_labels,
        captured_mutable_locals,
        valid_conversions,
        call_arg_targets,
        operator_targets,
        sam_conversions,
        smart_casts,
        smart_cast_declared_types,
        contextual_integer_types,
        discarded_lambda_values,
    } = input;

    let is_java = !sam_rule.is_kotlin();
    let unit_ty = if is_java {
        Type::new_unit(db)
    } else {
        crate::kotlin_view::unit_type(db, view)
    };
    let expr_type_at = |expr: ExprId<'db>| {
        expr_types
            .get(expr.into_raw().into_u32() as usize)
            .copied()
            .flatten()
    };
    let ground_opt = |ty: Type<'db>, label: &str| {
        let ty = substitute_solved_infer_vars(db, ty, solved_postponed);
        // A selected invocation checks arguments with its live captures.
        // Once the facts leave the body, publish the same projection or
        // approximation as the attributed callback type. Java retains
        // captures that belong to source expressions.
        let ty = if is_java {
            crate::walk::project_invocation_captures(db, view, ty)
        } else if ty.has_transient_capture(db) {
            crate::infer::kotlin::approximate_exit_captures(db, view, ty)
        } else {
            ty
        };
        ground(db, ty, label)
    };

    // 1. Invocations & varargs shapes (Java + Kotlin, including constructors).
    let mut inv_entries: Vec<(ExprId<'db>, LoweringInvocation<'db>)> = Vec::new();
    let mut seen_inv_exprs = FxHashSet::default();
    let mut coercion_entries: Vec<(ExprId<'db>, Coercion<'db>)> = Vec::new();

    for (call_expr, inv) in java_invocations {
        seen_inv_exprs.insert(call_expr);
        let member = member_def_id(
            db,
            file,
            members,
            inv.member.0,
            inv.member.1,
            DefKind::Function,
        );
        let solved_for_call = method_type_args.get(call_expr);
        let subst_method = |ty: Type<'db>| {
            let ty = if let Some(tp_owner) = inv.method_type_params
                && let Some(solved) = solved_for_call
                && solved.owner == tp_owner
            {
                substitute_owner_type_params(db, tp_owner, ty, &solved.args, None)
            } else {
                ty
            };
            ground_opt(ty, "an invocation type")
        };
        let vararg_element = inv.vararg_element.map(subst_method);
        let mut unchecked_args: Vec<(ExprId<'db>, Type<'db>)> = inv
            .unchecked_args
            .into_iter()
            .map(|(arg_expr, param_ty)| {
                let target_ty = subst_method(param_ty);
                if let Some(from_ty) = expr_type_at(arg_expr) {
                    coercion_entries.push((
                        arg_expr,
                        Coercion {
                            kind: CoercionKind::UncheckedErasure,
                            from: from_ty,
                            to: target_ty,
                        },
                    ));
                }
                (arg_expr, target_ty)
            })
            .collect();
        unchecked_args.sort_unstable_by_key(|(expr, _)| expr.into_raw().into_u32());
        unchecked_args.dedup_by_key(|(expr, _)| *expr);
        let polymorphic_cast_target = polymorphic_cast_targets
            .get(&call_expr)
            .copied()
            .map(|ty| ground_opt(ty, "a polymorphic cast target"));
        inv_entries.push((
            call_expr,
            LoweringInvocation {
                member,
                polymorphic_signature: inv.polymorphic_signature,
                vararg_element,
                unchecked_args: unchecked_args.into_boxed_slice(),
                unchecked_bound: inv.unchecked_bound,
                polymorphic_cast_target,
                signature_parameters: inv
                    .signature_parameters
                    .map(|params| params.iter().copied().map(subst_method).collect()),
                signature_result: inv.signature_result.map(subst_method),
                extension_receiver: None,
                suspend: false,
            },
        ));
    }

    let unfinished_calls: FxHashSet<_> = kotlin_invocations
        .iter()
        .filter_map(|(&call, fact)| {
            (fact.awaits_completion && method_type_args.get(call).is_none()).then_some(call)
        })
        .collect();
    for (call_expr, fact) in kotlin_invocations {
        if unfinished_calls.contains(&call_expr) {
            continue;
        }
        if !seen_inv_exprs.insert(call_expr) {
            continue;
        }
        let member = if fact.is_constructor {
            member_def_id(
                db,
                file,
                members,
                fact.member.0,
                fact.member.1,
                DefKind::Constructor,
            )
        } else {
            member_def_id(
                db,
                file,
                members,
                fact.member.0,
                fact.member.1,
                DefKind::Function,
            )
        };
        let solved_for_call = method_type_args.get(call_expr);
        let vararg_element = fact.vararg_element.map(|ty| {
            let ty = if let Some(solved) = solved_for_call {
                substitute_owner_type_params(db, solved.owner, ty, &solved.args, None)
            } else {
                ty
            };
            ground_opt(ty, "a Kotlin vararg type")
        });
        let ground_signature = |ty: Type<'db>| {
            let ty = if let Some(solved) = solved_for_call {
                substitute_owner_type_params(db, solved.owner, ty, &solved.args, None)
            } else {
                ty
            };
            ground_opt(ty, "a selected Kotlin signature type")
        };
        inv_entries.push((
            call_expr,
            LoweringInvocation {
                member,
                polymorphic_signature: false,
                vararg_element,
                unchecked_args: Box::new([]),
                unchecked_bound: false,
                polymorphic_cast_target: None,
                signature_parameters: fact
                    .signature_parameters
                    .map(|params| params.iter().copied().map(ground_signature).collect()),
                signature_result: fact.signature_result.map(ground_signature),
                extension_receiver: fact.extension_receiver.map(ground_signature),
                suspend: fact.suspend,
            },
        ));
    }
    let invocations = SparseMap::from_entries(inv_entries);
    let intrinsic_signatures = SparseMap::from_entries(
        intrinsic_signatures
            .into_iter()
            .map(|(expr, ty)| (expr, ground_opt(ty, "an intrinsic signature")))
            .collect(),
    );

    // 2. Assignment, functional (SAM-only), and lambda targets.
    let assignment_targets = SparseMap::from_entries(
        assignment_targets
            .into_iter()
            .map(|(expr, ty)| (expr, ground_opt(ty, "an assignment target")))
            .collect(),
    );
    let functional_targets = SparseMap::from_entries(
        functional_targets
            .into_iter()
            .filter_map(|(expr, ty)| {
                let grounded = ground_opt(ty, "a functional target");
                is_valid_sam_target(db, view, grounded, sam_rule).then_some((expr, grounded))
            })
            .collect(),
    );
    let lambda_targets = SparseMap::from_entries(
        lambda_targets
            .into_iter()
            .map(|(expr, ty)| (expr, ground_opt(ty, "a lambda target")))
            .collect(),
    );

    // 3. Reference sites (Java method refs + Kotlin callable refs).
    let mut ref_entries: Vec<(ExprId<'db>, LoweringReferenceSite<'db>)> = Vec::new();
    let mut seen_refs = FxHashSet::default();
    for (expr, site) in reference_sites {
        seen_refs.insert(expr);
        let raw_qualifier = raw_method_ref_qualifiers
            .get(&expr)
            .copied()
            .unwrap_or(false);
        let kt_meta = kotlin_callable_refs.get(&expr).copied();
        ref_entries.push((
            expr,
            LoweringReferenceSite {
                qualifier_type: Some(ground_opt(site.qualifier, "a reference site qualifier")),
                bound: site.bound,
                name: site.name,
                raw_qualifier,
                kotlin_adapted: kt_meta.is_some_and(|m| m.adapted),
                kotlin_property_mutable: kt_meta.and_then(|m| m.property_mutable),
            },
        ));
    }
    for (expr, (qualifier, bound, name)) in kotlin_reference_sites {
        if !seen_refs.insert(expr) {
            continue;
        }
        let kt_meta = kotlin_callable_refs.get(&expr).copied();
        let qualifier_type = qualifier.map(|q| ground_opt(q, "a Kotlin reference qualifier"));
        ref_entries.push((
            expr,
            LoweringReferenceSite {
                qualifier_type,
                bound,
                name,
                raw_qualifier: false,
                kotlin_adapted: kt_meta.is_some_and(|m| m.adapted),
                kotlin_property_mutable: kt_meta.and_then(|m| m.property_mutable),
            },
        ));
    }
    for (expr, meta) in kotlin_callable_refs {
        if !seen_refs.insert(expr) {
            continue;
        }
        let (bound, name, qualifier_type) = match &body.exprs[expr] {
            Expr::MethodRef {
                receiver,
                method_name,
                ..
            } => (
                receiver.is_some(),
                method_name.clone(),
                receiver.and_then(expr_type_at),
            ),
            _ => (false, SmolStr::default(), None),
        };
        ref_entries.push((
            expr,
            LoweringReferenceSite {
                qualifier_type,
                bound,
                name,
                raw_qualifier: false,
                kotlin_adapted: meta.adapted,
                kotlin_property_mutable: meta.property_mutable,
            },
        ));
    }
    let reference_sites = SparseMap::from_entries(ref_entries);

    // 4. Lambda receiver scopes (retaining `lambda` ExprId, type, label).
    let lambda_receiver_scopes = SparseMap::from_entries(
        lambda_receiver_scopes
            .iter()
            .filter_map(|(scope, literal)| {
                let ty = substitute_solved_infer_vars(db, literal.ty, solved_postponed);
                let ty = if !is_java && ty.has_transient_capture(db) {
                    crate::infer::kotlin::approximate_exit_captures(db, view, ty)
                } else {
                    ty
                };
                if ty.has_solver_state(db) {
                    return None;
                }
                let label = match body.exprs[literal.lambda] {
                    Expr::Lambda {
                        label: Some(written),
                        ..
                    } => Some(body.labels[written].name.clone()),
                    _ => implicit_lambda_labels.get(&literal.lambda).cloned(),
                };
                Some((
                    *scope,
                    LoweringLambdaReceiver {
                        lambda: literal.lambda,
                        ty,
                        label,
                    },
                ))
            })
            .collect(),
    );

    // 5. Coercions: only from validated conversion decisions at owning sites.
    let mut per_expr = Vec::new();
    for (expr, conv) in valid_conversions {
        let target = ground_opt(conv.target, "a conversion target");
        if let Some(from) = expr_type_at(expr) {
            per_expr.clear();
            classify_value_coercions(
                db,
                view,
                sam_rule,
                from,
                target,
                conv.constant_narrowing,
                &mut per_expr,
            );
            for c in per_expr.drain(..) {
                coercion_entries.push((expr, c));
            }
        }
    }
    let mut argument_targets = Vec::new();
    for (call_expr, pairs) in call_arg_targets {
        if unfinished_calls.contains(&call_expr) {
            continue;
        }
        for (arg_expr, target) in pairs {
            let target = method_type_args.get(call_expr).map_or(target, |solved| {
                substitute_owner_type_params(db, solved.owner, target, &solved.args, None)
            });
            let target = ground_opt(target, "a call argument target");
            argument_targets.push((arg_expr, target));
            if let Some(from) = expr_type_at(arg_expr) {
                per_expr.clear();
                classify_value_coercions(db, view, sam_rule, from, target, false, &mut per_expr);
                for c in per_expr.drain(..) {
                    coercion_entries.push((arg_expr, c));
                }
            }
        }
    }
    for (operand_expr, target) in operator_targets {
        let target = ground_opt(target, "an operator operand target");
        if let Some(from) = expr_type_at(operand_expr) {
            per_expr.clear();
            classify_value_coercions(db, view, sam_rule, from, target, false, &mut per_expr);
            for c in per_expr.drain(..) {
                coercion_entries.push((operand_expr, c));
            }
        }
    }
    for (expr, (pre_ty, target)) in &sam_conversions {
        let from = ground_opt(*pre_ty, "a SAM source type");
        let to = ground_opt(*target, "a SAM target type");
        if is_valid_sam_target(db, view, to, sam_rule)
            && !is_coercion_error(db, from)
            && !is_coercion_error(db, to)
            && from != to
        {
            coercion_entries.push((
                *expr,
                Coercion {
                    kind: CoercionKind::SamConversion,
                    from,
                    to,
                },
            ));
        }
    }
    for (expr, target) in functional_targets.iter() {
        if !sam_conversions.contains_key(&expr)
            && let Some(from) = expr_type_at(expr)
            && matches!(from.kind(db), TypeKind::Function { .. })
            && !is_coercion_error(db, from)
            && !is_coercion_error(db, *target)
            && from != *target
        {
            coercion_entries.push((
                expr,
                Coercion {
                    kind: CoercionKind::SamConversion,
                    from,
                    to: *target,
                },
            ));
        }
    }
    for (expr, (declared, narrowed)) in smart_cast_declared_types {
        if smart_casts.contains(&expr) {
            let declared = ground_opt(declared, "a smart-cast declared type");
            let narrowed = ground_opt(narrowed, "a smart-cast narrowed type");
            if !is_coercion_error(db, declared) && !is_coercion_error(db, narrowed) {
                coercion_entries.push((
                    expr,
                    Coercion {
                        kind: CoercionKind::SmartCast,
                        from: declared,
                        to: narrowed,
                    },
                ));
            }
        }
    }
    for (&expr, &ctx_ty) in contextual_integer_types {
        if let Some(from) = expr_type_at(expr) {
            let to = ground_opt(ctx_ty, "a contextual integer type");
            if from != to && !is_coercion_error(db, from) && !is_coercion_error(db, to) {
                coercion_entries.push((
                    expr,
                    Coercion {
                        kind: CoercionKind::PrimitiveNarrowing,
                        from,
                        to,
                    },
                ));
            }
        }
    }
    for &lambda_expr in discarded_lambda_values {
        if let Expr::Lambda {
            body: lambda_body, ..
        } = body.exprs[lambda_expr]
        {
            let mut tail = lambda_body;
            let mut has_value = true;
            loop {
                match &body.exprs[tail] {
                    Expr::Block { tail: Some(t), .. } => tail = *t,
                    Expr::Block { tail: None, .. } => {
                        has_value = false;
                        break;
                    }
                    _ => break,
                }
            }
            if has_value
                && let Some(from) = expr_type_at(tail)
                && !is_coercion_error(db, from)
                && !from.has_solver_state(db)
                && !crate::kotlin_view::is_unit(db, view, from)
                && !from.is_nothing(db)
            {
                coercion_entries.push((
                    tail,
                    Coercion {
                        kind: CoercionKind::UnitCoercion,
                        from,
                        to: unit_ty,
                    },
                ));
            }
        }
    }

    sort_and_dedup_argument_targets(db, &mut argument_targets);
    sort_and_dedup_coercions(db, &mut coercion_entries);

    BodyLoweringFacts {
        invocations,
        intrinsic_signatures,
        method_type_args: method_type_args.clone(),
        assignment_targets,
        argument_targets: argument_targets.into_boxed_slice(),
        functional_targets,
        lambda_targets,
        reference_sites,
        lambda_receiver_scopes,
        captured_mutable_locals,
        coercions: coercion_entries.into_boxed_slice(),
    }
}

fn sort_and_dedup_argument_targets<'db>(
    db: &'db dyn Db,
    targets: &mut Vec<(ExprId<'db>, Type<'db>)>,
) {
    targets.sort_by_cached_key(|&(expr, ty)| {
        (
            expr.into_raw().into_u32(),
            crate::infer::constraints::canonical_type_key(db, ty),
        )
    });
    targets.dedup();
}

fn sort_and_dedup_coercions<'db>(db: &'db dyn Db, entries: &mut Vec<(ExprId<'db>, Coercion<'db>)>) {
    entries.sort_by_cached_key(|&(expr, c)| {
        (
            expr.into_raw().into_u32(),
            c.kind,
            crate::infer::constraints::canonical_type_key(db, c.from),
            crate::infer::constraints::canonical_type_key(db, c.to),
        )
    });
    entries.dedup();
}

/// Whether `ty` is a valid functional (SAM) interface target under `rule`.
pub(crate) fn is_valid_sam_target<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
    rule: SamRule,
) -> bool {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => matches!(
            functional_shape(db, view, *base, rule),
            Some(FunctionalShape::Functional { .. })
        ),
        _ => false,
    }
}

/// Whether `ty` is or contains a genuine unresolved error type rather than a
/// modeled Kotlin builtin class in a compilation without the standard library.
pub(crate) fn is_coercion_error<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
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
                    && !vlie_def::is_kotlin_builtin(base.fqn_ref(db))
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
            TypeKind::Alias { expansion, .. } => stack.push(*expansion),
            captured @ TypeKind::Captured { .. } => {
                stack.extend(captured.capture_bounds());
            }
            _ => return true,
        }
    }
    false
}

/// Classify value-level coercions converting `from` to `to` for Java or Kotlin
/// and append each applied [`Coercion`] to `out`.
pub(crate) fn classify_value_coercions<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    sam_rule: SamRule,
    from: Type<'db>,
    to: Type<'db>,
    constant_narrowing: bool,
    out: &mut Vec<Coercion<'db>>,
) {
    if from == to
        || is_coercion_error(db, from)
        || is_coercion_error(db, to)
        || from.has_solver_state(db)
        || to.has_solver_state(db)
        || matches!(from.kind(db), TypeKind::Never | TypeKind::Unit)
        || matches!(to.kind(db), TypeKind::Never | TypeKind::Unit)
    {
        return;
    }

    if sam_rule.is_kotlin() {
        classify_kotlin_coercions(db, view, sam_rule, from, to, out);
    } else {
        classify_java_coercions(db, view, from, to, constant_narrowing, out);
    }
}

fn classify_java_coercions<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    from: Type<'db>,
    to: Type<'db>,
    constant_narrowing: bool,
    out: &mut Vec<Coercion<'db>>,
) {
    use crate::castability::boxed_primitive_of;
    use crate::subtype_checker::primitives::{boxed_type, can_widen_primitive};

    let unboxed_primitive = |ty: Type<'db>| match ty.kind(db) {
        TypeKind::Applied { base, .. } => boxed_primitive_of(db, *base),
        _ => None,
    };

    match (from.kind(db), to.kind(db)) {
        (TypeKind::Primitive(p_from), TypeKind::Primitive(p_to)) if p_from != p_to => {
            if can_widen_primitive(*p_from, *p_to) {
                out.push(Coercion {
                    kind: CoercionKind::PrimitiveWidening,
                    from,
                    to,
                });
            } else if constant_narrowing
                && matches!(
                    p_from,
                    PrimitiveType::Byte
                        | PrimitiveType::Short
                        | PrimitiveType::Char
                        | PrimitiveType::Int
                )
                && matches!(
                    p_to,
                    PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
                )
            {
                out.push(Coercion {
                    kind: CoercionKind::PrimitiveNarrowing,
                    from,
                    to,
                });
            }
        }
        (TypeKind::Primitive(p_from), _) => {
            // JLS 5.2 constant narrowing followed by boxing (`Byte b = 1`).
            if constant_narrowing
                && matches!(
                    p_from,
                    PrimitiveType::Byte
                        | PrimitiveType::Short
                        | PrimitiveType::Char
                        | PrimitiveType::Int
                )
                && let Some(target_prim) = unboxed_primitive(to)
                && target_prim != *p_from
                && !can_widen_primitive(*p_from, target_prim)
            {
                let narrowed = Type::new_primitive(db, target_prim);
                out.push(Coercion {
                    kind: CoercionKind::PrimitiveNarrowing,
                    from,
                    to: narrowed,
                });
                out.push(Coercion {
                    kind: CoercionKind::Boxing,
                    from: narrowed,
                    to,
                });
                return;
            }
            // Boxing is valid only when `boxed(p_from)` converts to `to`
            // (never for invalid assignments such as `String s = 1`).
            let boxed = boxed_type(*p_from, db, view);
            let same_wrapper = unboxed_primitive(to) == Some(*p_from);
            if same_wrapper
                || (!boxed.has_error(db)
                    && SubtypeChecker::new(db, view).is_assignable(
                        boxed.with_nullability_stripped(db),
                        to.with_nullability_stripped(db),
                    ))
            {
                out.push(Coercion {
                    kind: CoercionKind::Boxing,
                    from,
                    to,
                });
            }
        }
        (_, TypeKind::Primitive(p_to)) => {
            if let Some(unboxed_prim) = unboxed_primitive(from)
                && (unboxed_prim == *p_to || can_widen_primitive(unboxed_prim, *p_to))
            {
                let unboxed = Type::new_primitive(db, unboxed_prim);
                out.push(Coercion {
                    kind: CoercionKind::Unboxing,
                    from,
                    to: unboxed,
                });
                if unboxed_prim != *p_to {
                    out.push(Coercion {
                        kind: CoercionKind::PrimitiveWidening,
                        from: unboxed,
                        to,
                    });
                }
            }
        }
        _ => {
            if crate::infer::java::raw_unchecked_conversion(db, view, from, to) {
                out.push(Coercion {
                    kind: CoercionKind::UncheckedErasure,
                    from,
                    to,
                });
            }
        }
    }
}

fn classify_kotlin_coercions<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    sam_rule: SamRule,
    from: Type<'db>,
    to: Type<'db>,
    out: &mut Vec<Coercion<'db>>,
) {
    let mut checker = SubtypeChecker::new(db, view).with_sam_rule(sam_rule);
    let kotlin_prim = |ty: Type<'db>| {
        crate::kotlin_view::primitive_of(db, ty)
            .or_else(|| crate::kotlin_view::primitive_of_kotlin_class(db, ty))
            .or_else(|| match ty.kind(db) {
                TypeKind::Applied { base, .. } => crate::castability::boxed_primitive_of(db, *base),
                _ => None,
            })
    };
    let from_prim = kotlin_prim(from);
    let to_prim = kotlin_prim(to);
    let from_platform = from.nullability(db) == Nullability::Unknown;

    // A coercion is recorded only when `from` actually converts to `to` under
    // Kotlin's assignability / SAM / suspend rules.
    let same_prim_platform_unbox = from_platform
        && from_prim.is_some()
        && from_prim == to_prim
        && to.nullability(db) == Nullability::NotNull;
    let suspend_conversion = match (from.kind(db), to.kind(db)) {
        (
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend: false,
            },
            TypeKind::Function { suspend: true, .. },
        ) => {
            let lifted = Type::new(
                db,
                TypeKind::Function {
                    receiver: *receiver,
                    params: params.clone(),
                    ret: *ret,
                    suspend: true,
                },
                from.nullability(db),
            );
            checker.is_assignable(lifted, to)
        }
        _ => false,
    };
    let sam_conversion = sam_conversion_compatible(db, view, sam_rule, &mut checker, from, to);

    if !same_prim_platform_unbox
        && !suspend_conversion
        && !sam_conversion
        && !checker.is_assignable(from, to)
    {
        return;
    }

    // Platform type (`T!`) checked against a non-null Kotlin target (`T`).
    if from_platform
        && to.nullability(db) == Nullability::NotNull
        && crate::refinements::type_excludes_null(db, view, to)
    {
        out.push(Coercion {
            kind: CoercionKind::NullCheck,
            from,
            to,
        });
    }

    // Function value or lambda converted to a Kotlin `fun interface` or Java
    // functional (SAM) interface.
    if sam_conversion {
        out.push(Coercion {
            kind: CoercionKind::SamConversion,
            from,
            to,
        });
    }

    // Plain function converted to a `suspend` function target.
    if suspend_conversion {
        out.push(Coercion {
            kind: CoercionKind::SuspendConversion,
            from,
            to,
        });
    }

    // Kotlin JVM primitive boxing / unboxing (`Int` -> `Int?` / `Any` / `T`,
    // or platform `Integer!` -> `Int`).
    let from_non_null_prim = from_prim.is_some() && from.nullability(db) == Nullability::NotNull;
    let to_non_null_prim = to_prim.is_some() && to.nullability(db) == Nullability::NotNull;
    if from_non_null_prim && !to_non_null_prim {
        out.push(Coercion {
            kind: CoercionKind::Boxing,
            from,
            to,
        });
    } else if !from_non_null_prim && to_non_null_prim && from_prim == to_prim {
        out.push(Coercion {
            kind: CoercionKind::Unboxing,
            from,
            to,
        });
    }
}

fn sam_conversion_compatible<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    sam_rule: SamRule,
    checker: &mut SubtypeChecker<'db>,
    from: Type<'db>,
    to: Type<'db>,
) -> bool {
    let TypeKind::Function {
        receiver, params, ..
    } = from.kind(db)
    else {
        return false;
    };
    let TypeKind::Applied { base, args, outer } = to.kind(db) else {
        return false;
    };
    if from.nullability(db) == Nullability::Nullable && to.nullability(db) != Nullability::Nullable
    {
        return false;
    }
    let Some(FunctionalShape::Functional {
        method: (owner, member_index),
        ..
    }) = functional_shape(db, view, *base, sam_rule)
    else {
        return false;
    };
    if !checker.is_assignable(from, to) {
        return false;
    }
    let Some(sam_params) =
        crate::member_parameters::member_parameters_in_view(db, view, *base, owner, member_index)
    else {
        return true;
    };
    if sam_params.method_owner.is_some() {
        return true;
    }
    let from_arity = usize::from(receiver.is_some()) + params.len();
    if from_arity != sam_params.types.len() {
        return false;
    }
    let Some(adaptation) = SamDescriptorAdaptation::new(db, view, *base, args, *outer) else {
        return true;
    };
    receiver
        .iter()
        .chain(params.iter())
        .zip(sam_params.types.iter())
        .all(|(&from_p, &sam_p)| {
            let sam_p = adaptation.adapt(db, view, sam_p);
            checker.is_assignable(sam_p, from_p)
        })
}

#[cfg(test)]
mod tests {
    use vlie_def::{ClassViewKey, resolve_type_id_in_view};
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};

    use super::*;

    #[test]
    fn kotlin_invalid_sam_and_suspend_mismatches_record_no_coercion() {
        let (mut db, sf) = TestDb::single_kotlin(
            "fun interface Consumer { fun accept(x: Int) }\n\
             fun interface Runnable { fun run() }",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let consumer_id = resolve_type_id_in_view(db, view, "", "Consumer").expect("Consumer");
        let consumer = Type::new(
            db,
            TypeKind::Applied {
                base: consumer_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let int_ty = crate::kotlin_view::value_type(db, view, PrimitiveType::Int);
        let string_ty = Type::new(
            db,
            TypeKind::Applied {
                base: TypeId::new(
                    db,
                    DeclOrigin::Error,
                    FqName::from_segments("kotlin", &["String"]),
                ),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let unit_ty = crate::kotlin_view::unit_type(db, view);
        let fn_ty = |params: &[_], suspend: bool| {
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: params.into(),
                    ret: unit_ty,
                    suspend,
                },
                Nullability::NotNull,
            )
        };

        let mut out = Vec::new();
        // Arity mismatch: () -> Unit to Consumer(Int)
        classify_value_coercions(
            db,
            view,
            SamRule::Kotlin,
            fn_ty(&[], false),
            consumer,
            false,
            &mut out,
        );
        assert!(
            out.iter().all(|c| c.kind != CoercionKind::SamConversion),
            "arity mismatch must not record SamConversion: {out:?}"
        );

        // Parameter type mismatch: (String) -> Unit to Consumer(Int)
        out.clear();
        classify_value_coercions(
            db,
            view,
            SamRule::Kotlin,
            fn_ty(&[string_ty], false),
            consumer,
            false,
            &mut out,
        );
        assert!(
            out.iter().all(|c| c.kind != CoercionKind::SamConversion),
            "param type mismatch must not record SamConversion: {out:?}"
        );

        // Valid SAM conversion: (Int) -> Unit to Consumer(Int)
        out.clear();
        classify_value_coercions(
            db,
            view,
            SamRule::Kotlin,
            fn_ty(&[int_ty], false),
            consumer,
            false,
            &mut out,
        );
        assert!(out.iter().any(|c| c.kind == CoercionKind::SamConversion));

        // Invalid suspend conversions (arity and parameter type mismatches)
        for bad_from in [fn_ty(&[], false), fn_ty(&[string_ty], false)] {
            out.clear();
            classify_value_coercions(
                db,
                view,
                SamRule::Kotlin,
                bad_from,
                fn_ty(&[int_ty], true),
                false,
                &mut out,
            );
            assert!(
                out.iter()
                    .all(|c| c.kind != CoercionKind::SuspendConversion),
                "invalid suspend mismatch must not record SuspendConversion: {out:?}"
            );
        }

        // Valid suspend conversion: (Int) -> Unit to suspend (Int) -> Unit
        out.clear();
        classify_value_coercions(
            db,
            view,
            SamRule::Kotlin,
            fn_ty(&[int_ty], false),
            fn_ty(&[int_ty], true),
            false,
            &mut out,
        );
        assert!(
            out.iter()
                .any(|c| c.kind == CoercionKind::SuspendConversion)
        );
    }

    #[test]
    fn argument_targets_and_coercions_dedup_deterministically() {
        let db = TestDb::default();
        let db = db.db();
        let e0: ExprId<'_> = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(0));
        let int_ty = Type::new_primitive(db, PrimitiveType::Int);
        let long_ty = Type::new_primitive(db, PrimitiveType::Long);
        let double_ty = Type::new_primitive(db, PrimitiveType::Double);

        let mut t1 = vec![(e0, long_ty), (e0, int_ty), (e0, long_ty)];
        let mut t2 = vec![(e0, int_ty), (e0, long_ty), (e0, int_ty)];
        sort_and_dedup_argument_targets(db, &mut t1);
        sort_and_dedup_argument_targets(db, &mut t2);
        assert_eq!(t1, t2);
        assert_eq!(t1.len(), 2);

        let c_a = Coercion {
            kind: CoercionKind::PrimitiveWidening,
            from: int_ty,
            to: long_ty,
        };
        let c_b = Coercion {
            kind: CoercionKind::PrimitiveWidening,
            from: int_ty,
            to: double_ty,
        };
        let mut e1 = vec![(e0, c_b), (e0, c_a), (e0, c_b)];
        let mut e2 = vec![(e0, c_a), (e0, c_b), (e0, c_a)];
        sort_and_dedup_coercions(db, &mut e1);
        sort_and_dedup_coercions(db, &mut e2);
        assert_eq!(e1, e2);
        assert_eq!(e1.len(), 2);
    }

    #[test]
    fn sam_conversion_compatible_handles_contravariant_and_star_wildcards() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class String {}");
        db.add_java("package java.lang; public class Integer {}");
        let (_, java_file) = db.add_java("interface Consumer<T> { void accept(T t); }\n");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, java_file);
        let consumer_id = resolve_type_id_in_view(db, view, "", "Consumer").expect("Consumer");
        let applied = |pkg: &str, name: &str| {
            Type::new(
                db,
                TypeKind::Applied {
                    base: resolve_type_id_in_view(db, view, pkg, name).expect(name),
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            )
        };
        let object_ty = applied("java.lang", "Object");
        let string_ty = applied("java.lang", "String");
        let integer_ty = applied("java.lang", "Integer");
        let unit_ty = Type::new_unit(db);
        let fn_of = |param| {
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([param]),
                    ret: unit_ty,
                    suspend: false,
                },
                Nullability::NotNull,
            )
        };
        let consumer_super_string = Type::new(
            db,
            TypeKind::Applied {
                base: consumer_id,
                args: Box::new([vlie_types::TypeArg::Contravariant(string_ty)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let consumer_star = Type::new(
            db,
            TypeKind::Applied {
                base: consumer_id,
                args: Box::new([vlie_types::TypeArg::Star]),
                outer: None,
            },
            Nullability::NotNull,
        );

        let mut checker = SubtypeChecker::new(db, view).with_sam_rule(SamRule::Java);
        assert!(
            sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(string_ty),
                consumer_super_string,
            ),
            "(String) -> void must convert to Consumer<? super String>"
        );
        assert!(
            sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(object_ty),
                consumer_super_string,
            ),
            "(Object) -> void must convert to Consumer<? super String>"
        );
        assert!(
            !sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(integer_ty),
                consumer_super_string,
            ),
            "(Integer) -> void must not convert to Consumer<? super String>"
        );
        assert!(
            sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(object_ty),
                consumer_star,
            ),
            "(Object) -> void must convert to Consumer<?>"
        );
        assert!(
            !sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(integer_ty),
                consumer_star,
            ),
            "(Integer) -> void must not convert to Consumer<?>"
        );
    }

    #[test]
    fn sam_descriptor_adaptation_erases_raw_targets_and_preserves_partial_wildcard_bounds() {
        let mut db = TestDb::new();
        db.add_java("package java.lang; public class Object {}");
        db.add_java("package java.lang; public class String {}");
        let (_, java_file) = db.add_java(
            "class Box<T> {}\n\
             interface RawConsumer<T> { void accept(Box<T> b); }\n\
             interface Bounded<M extends Box<Missing>> { void on(M m); }\n",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, java_file);
        let box_id = resolve_type_id_in_view(db, view, "", "Box").expect("Box");
        let raw_consumer_id =
            resolve_type_id_in_view(db, view, "", "RawConsumer").expect("RawConsumer");
        let bounded_id = resolve_type_id_in_view(db, view, "", "Bounded").expect("Bounded");
        let string_ty = Type::new(
            db,
            TypeKind::Applied {
                base: resolve_type_id_in_view(db, view, "java.lang", "String").expect("String"),
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let raw_box = Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let box_of_string = Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::new([vlie_types::TypeArg::Invariant(string_ty)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let unit_ty = Type::new_unit(db);
        let fn_of = |param| {
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([param]),
                    ret: unit_ty,
                    suspend: false,
                },
                Nullability::NotNull,
            )
        };

        // 1. Raw functional interface: `RawConsumer` erases `Box<T>` to raw `Box`
        // (JLS 9.9), NOT `Box<Object>`.
        let t_param = Type::new(
            db,
            TypeKind::TypeParam {
                owner: raw_consumer_id,
                index: 0,
            },
            Nullability::NotNull,
        );
        let box_of_t = Type::new(
            db,
            TypeKind::Applied {
                base: box_id,
                args: Box::new([vlie_types::TypeArg::Invariant(t_param)]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let raw_adapt = SamDescriptorAdaptation::new(db, view, raw_consumer_id, &[], None)
            .expect("raw adaptation");
        assert!(raw_adapt.is_raw());
        let adapted_raw_param = raw_adapt.adapt(db, view, box_of_t);
        assert!(
            matches!(
                adapted_raw_param.kind(db),
                TypeKind::Applied { base, args, .. } if *base == box_id && args.is_empty()
            ),
            "raw RawConsumer must erase Box<T> to raw Box, got {adapted_raw_param:?}"
        );

        let raw_consumer = Type::new(
            db,
            TypeKind::Applied {
                base: raw_consumer_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let mut checker = SubtypeChecker::new(db, view).with_sam_rule(SamRule::Java);
        assert!(
            sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(raw_box),
                raw_consumer,
            ),
            "(Box) -> void must convert to raw RawConsumer"
        );
        assert!(
            sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(box_of_string),
                raw_consumer,
            ),
            "(Box<String>) -> void must convert to raw RawConsumer via erased Box"
        );
        assert!(
            !sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(string_ty),
                raw_consumer,
            ),
            "(String) -> void must not convert to raw RawConsumer"
        );

        // 2. Wildcard functional interface with partially unresolved bound
        // `Bounded<M extends Box<Missing>>` used as `Bounded<?>`: preserves
        // the outer classifier `Box` rather than collapsing to `Object`.
        let m_param = Type::new(
            db,
            TypeKind::TypeParam {
                owner: bounded_id,
                index: 0,
            },
            Nullability::NotNull,
        );
        let star_adapt =
            SamDescriptorAdaptation::new(db, view, bounded_id, &[vlie_types::TypeArg::Star], None)
                .expect("wildcard adaptation");
        assert!(!star_adapt.is_raw());
        let adapted_bounded_param = star_adapt.adapt(db, view, m_param);
        assert!(
            matches!(
                adapted_bounded_param.kind(db),
                TypeKind::Applied { base, .. } if *base == box_id
            ),
            "Bounded<?> must preserve outer Box from `M extends Box<Missing>`, got {adapted_bounded_param:?}"
        );

        let bounded_star = Type::new(
            db,
            TypeKind::Applied {
                base: bounded_id,
                args: Box::new([vlie_types::TypeArg::Star]),
                outer: None,
            },
            Nullability::NotNull,
        );
        assert!(
            sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(box_of_string),
                bounded_star,
            ),
            "(Box<String>) -> void must convert to Bounded<?>"
        );
        assert!(
            !sam_conversion_compatible(
                db,
                view,
                SamRule::Java,
                &mut checker,
                fn_of(string_ty),
                bounded_star,
            ),
            "(String) -> void must not convert to Bounded<?>"
        );
    }
}
