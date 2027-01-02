// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The mutable inference context of one body, and its completion to a result.

mod construction;
mod definitions;
mod detached;
mod env;
mod extras;
mod fixup;
mod in_progress;
mod positions;
mod publication;
mod records;
mod result_expressions;

pub use definitions::{MemberKinds, member_def_id};
pub use detached::is_subtype_in_scope;
pub use in_progress::InProgressResult;
pub use publication::ground;
pub use records::{
    CallContractNarrowings, CallableRefMeta, CallbackInputs, DeferredAssignability,
    DeferredAssignabilityKind, DeferredLambda, DelegateConstraint, Expected, Invocation,
    KotlinInvocationFact, LambdaFrame, LambdaReceiver, LambdaReturnExit, LambdaReturnFrame,
    LambdaValueExits, LexicalEnvironment, LivePclaFrame, PendingLocalSmartcast, ReturnExpectation,
    SmartcastDemand, UnstableSmartcast, UnstableTypeTest, ValidConversion,
};
pub use result_expressions::{branch_result_is_postponed, switch_results};
pub use vlie_type_hierarchy::type_resolve::{
    BodyTypeName, EnclosingTypeParams, class_type, enclosing_type_of, enclosing_type_of_ref,
    primitive_type, resolve_classfile_type_ref, resolve_type_ref_impl,
    resolve_type_ref_with_optional_type_params_scoped, resolve_type_ref_with_owner,
    resolve_type_ref_with_type_params, resolve_type_ref_with_type_params_scoped,
    substitute_enclosing, type_args_as_types,
};
pub use vlie_type_views::owner_subst::{rename_owner_type_params, substitute_owner_type_params};
pub use vlie_type_views::platform_reading::canonicalize_type_in_view;

use std::cell::OnceCell;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use vlie_hir_queries::{
    BindingId, BodyWithSourceMap, CapturedIt, ClassImplicitParams, ExprId, FunctionLoc,
    ImplicitParam,
};
use vlie_inference_flow_facts::InferenceFlow;
use vlie_name_resolution::FileImportMap;
use vlie_salsa::{Db, FileId, TypeId};
use vlie_type_model::{InferTy, InferVarId, Type};

use crate::pcla::Pcla;
use crate::state::{
    ChangedSignatures, DiamondSelection, ImplicitIt, InferenceStage, JavaProperty, NestedCall,
    ReceiverSelection, ReferenceSite, ReferencedMethod,
};
use crate::table::InferenceTable;

/// A local identity that must remain stable for an excluded `when` value.
type RuledOutLocal<'db> = (
    FunctionLoc<'db>,
    vlie_hir_queries::BindingId<'db>,
    crate::refinements::LocalRead<'db>,
);

/// Per-function inference state.
///
/// Created at the start of `inference`, drives the three-phase walk, and
/// consumed by [`InferenceContext::fixup_with_lowering_facts`] to produce the
/// final `InferenceResult`.
pub struct InferenceContext<'db> {
    pub db: &'db dyn Db,
    /// The file of the body, whose compilation's view every library
    /// declaration the walk reads comes through (ADR-0571).
    pub file: FileId,
    /// The view of `file`'s compilation, which every read of a library
    /// class's shape takes (ADR-0620).
    pub view: vlie_declaration_index::ClassViewKey<'db>,
    pub func: FunctionLoc<'db>,
    /// Keeps the Arc alive so body/scopes remain valid.
    pub bwsm: Arc<BodyWithSourceMap<'db>>,
    /// The syntax sites of `bwsm`, read on the first [`Self::sites`] call, so
    /// a walk that reports nothing at a site never records them (ADR-0862).
    pub sites: OnceCell<Arc<vlie_hir_queries::BodySites<'db>>>,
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
    expected_stack: Vec<Expected<'db>>,
    /// What a `return` in the body currently being walked returns to: the
    /// enclosing method's declared return type, or the innermost lambda's.
    /// Separate from `expected_stack` because a Java block hides the expected
    /// type from its statements, and a `return` statement still needs it.
    pub return_targets: Vec<Option<InferTy<'db>>>,
    /// What a `yield` in the switch-expression arm currently being walked
    /// yields to: the switch expression's own target.
    yield_targets: Vec<Option<InferTy<'db>>>,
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
    /// See [`vlie_hir_queries::InferenceResult::compound_assign_operator`].
    pub compound_assign_operators: FxHashMap<ExprId<'db>, vlie_hir_queries::CompoundAssignOperator>,
    /// The result of each Kotlin call whose own type arguments hold a
    /// captured type, before the published type approximates it.
    pub captured_results: FxHashMap<ExprId<'db>, Type<'db>>,
    /// The places that the conditions of the entries typed so far wrote, by
    /// the `when` whose subject they test.
    pub condition_writes:
        FxHashMap<ExprId<'db>, FxHashSet<vlie_inference_flow_facts::NarrowTarget<'db>>>,
    /// See [`vlie_hir_queries::InferenceExtras::ruled_out`].
    pub ruled_out: FxHashMap<ExprId<'db>, Box<[vlie_hir_queries::Narrowing<'db>]>>,
    /// The `when`s of `ruled_out` whose subject is a local that a closure
    /// writes, with the body declaring it and the read that has to be
    /// stable.
    pub ruled_out_locals: FxHashMap<ExprId<'db>, SmallVec<[RuledOutLocal<'db>; 2]>>,
    /// The function each Kotlin operator calls, see
    /// [`vlie_hir_queries::InferenceResult::operator_resolutions_of`].
    pub operator_resolutions: FxHashMap<ExprId<'db>, (TypeId<'db>, u32)>,
    /// The property of a Java getter each expression reads, which a write to
    /// the expression takes the setter from.
    pub java_properties: FxHashMap<ExprId<'db>, JavaProperty<'db>>,
    /// See [`vlie_hir_queries::InferenceResult::calls_java_property`].
    pub java_property_calls: FxHashSet<ExprId<'db>>,
    /// See [`vlie_hir_queries::InferenceResult::update_setter`].
    pub update_setters: FxHashMap<ExprId<'db>, (TypeId<'db>, u32)>,
    /// The locals a processor plugin makes final (ADR-0688).
    pub final_bindings: FxHashSet<vlie_hir_queries::BindingId<'db>>,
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
    pub implicit_return_calls: FxHashMap<ExprId<'db>, vlie_hir_queries::ImplicitReturnRead<'db>>,
    /// The `invoke` operator each Kotlin call of a value reaches. The call
    /// itself resolves to the value its callee names.
    pub invoked_operators: FxHashMap<ExprId<'db>, (TypeId<'db>, u32)>,
    /// The `provideDelegate`, `getValue` and `setValue` that each delegate
    /// expression's property calls.
    pub delegate_operators: FxHashMap<ExprId<'db>, Vec<(TypeId<'db>, u32)>>,
    pub delegate_constraints: FxHashMap<ExprId<'db>, DelegateConstraint<'db>>,
    /// The reads of a Kotlin local that a smart cast applies to.
    pub smart_cast_reads: FxHashSet<ExprId<'db>>,
    /// See [`vlie_hir_queries::InferenceExtras::smart_casts`]. A read typed again
    /// keeps what its last typing decided.
    pub smart_casts: FxHashSet<ExprId<'db>>,
    /// See [`vlie_hir_queries::InferenceExtras::value_callees`], each local with the
    /// body that declares it.
    pub value_callees: FxHashMap<ExprId<'db>, (FunctionLoc<'db>, vlie_hir_queries::BindingId<'db>)>,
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
    /// [`vlie_hir_queries::InferenceResult::class_facts`]).
    pub class_facts: FxHashMap<vlie_hir_queries::InnerClass, vlie_hir_queries::Facts<'db>>,
    /// Value identities that hold when a class is declared.
    pub class_aliases: FxHashMap<vlie_hir_queries::InnerClass, vlie_hir_queries::ValueAliases<'db>>,
    /// Facts of captured places on entry to an anonymous initializer.
    initializer_entry: Option<vlie_hir_queries::InitializerFlow<'db>>,
    /// Types bound to locals (binding_id → InferTy).
    pub binding_types: FxHashMap<BindingId<'db>, InferTy<'db>>,
    /// The record component type each nested pattern of a record pattern
    /// matches (see `InferenceResult::record_component_types`).
    pub record_component_types: FxHashMap<vlie_hir_queries::PatId<'db>, Type<'db>>,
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
    pub(crate) enclosing_write_values: FxHashMap<ExprId<'db>, Option<Type<'db>>>,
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
    assignment_values: FxHashMap<ExprId<'db>, InferTy<'db>>,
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
    pub lambda_receiver_scopes: FxHashMap<vlie_hir_queries::ScopeIdx<'db>, LambdaReceiver<'db>>,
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
    pub class_implicit_params: FxHashMap<vlie_hir_queries::InnerClass, ClassImplicitParams<'db>>,
    /// The Kotlin calls whose result only the result of their one callback
    /// says anything of.
    pub open_calls: FxHashSet<ExprId<'db>>,
    /// Kotlin `callsInPlace` invocation kinds used to invalidate writes
    /// before entering a lambda that can run more than once.
    pub in_place_lambdas: FxHashMap<ExprId<'db>, vlie_binary_declarations::InvocationKind>,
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
    pub callee_facts: FxHashMap<ExprId<'db>, vlie_inference_flow_facts::FlowNodeId>,
    /// The implicit receiver that supplied the property each bare name reads,
    /// where a smart cast of a receiver was in force and so may have given the
    /// receiver that property. A condition is analyzed for its facts after the
    /// casts its operands were read under are gone.
    pub property_receivers: FxHashMap<ExprId<'db>, vlie_hir_queries::PropertyReceiver<'db>>,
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
    pub kotlin_suspended: FxHashMap<ExprId<'db>, vlie_inference_flow_facts::FlowNodeId>,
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
    /// `crate::BodyLoweringFacts` alongside
    /// [`vlie_hir_queries::InferenceResult`]. Defaults to `false` so batch
    /// `vlie check` pays nothing.
    pub record_lowering_facts: bool,
    /// Per-call validated argument parameter types, keyed by the call
    /// expression so retyping via `begin_call` clears stale targets cleanly.
    pub call_arg_targets: FxHashMap<ExprId<'db>, Vec<(ExprId<'db>, Type<'db>)>>,
    /// Selected Kotlin call or constructor member and optional varargs element
    /// type, recorded only when `record_lowering_facts` is `true`.
    pub kotlin_invocations: FxHashMap<ExprId<'db>, KotlinInvocationFact<'db>>,
    /// Signature of a language intrinsic or a functional expression with a
    /// contextual descriptor independent of conversion success.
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
    /// Count of entries saved or restored by speculative call attribution.
    #[cfg(feature = "test-utils")]
    pub speculative_rollback_entries: usize,
}
