// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tracked HIR lowering and body queries, flow analysis, contracts, and
//! inference fact tables.
//!
//! Re-exports the core HIR types from `vlie-hir-model` and the language-specific
//! lowering helpers from `vlie-hir-lower-java` and `vlie-hir-lower-kotlin`,
//! while providing the tracked Salsa queries (`function_body`, `body_sites`,
//! `decl_name_ranges`, `bodies`, `flow`, `contracts`) that tie them together.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Shifting an unchanged body preserves memoized consumers and resolves source sites against the current base | incremental recomputation | REQ-2602 | `tests/crates/vlie-hir-queries-tests/tests/it/incremental.rs::edits_in_an_earlier_body_backdate_the_later_body_and_sites` |
//! | Editing a different file leaves body and site queries cached | incremental recomputation | REQ-9880 | `tests/crates/vlie-hir-queries-tests/tests/it/incremental.rs::editing_another_file_does_not_execute_unchanged_body_queries` |
//! | Evicted body and site memos recompute equal values | incremental recomputation | REQ-2622 | `tests/crates/vlie-hir-queries-tests/tests/it/incremental.rs::evicted_bodies_and_sites_recompute_equal_results` |
//! | A cancelled lowering unwinds and can be evaluated again | concurrency or cancellation | — | `tests/crates/vlie-hir-queries-tests/tests/it/incremental.rs::cancellation_during_body_query_can_be_retried` |
//! | Declaration name ranges follow the current file positions | incremental recomputation | — | `tests/crates/vlie-hir-queries-tests/tests/it/incremental.rs::declaration_name_ranges_follow_shifted_declarations` |
//! | Declaration pointers are built once and resolve correctly after an edit | incremental recomputation | REQ-2602 | `tests/crates/vlie-hir-queries-tests/tests/it/declaration_pointer_queries.rs::declaration_ptrs_recomputes_on_edit` |
//! | Source contract extraction backdates on edits outside the contract | incremental recomputation | — | `tests/crates/vlie-hir-queries-tests/tests/it/query_api/contracts.rs::body_edit_outside_contract_preserves_effects_and_contract_edit_updates_them` |
//! | Contract condition extraction stops at its depth limit while preserving smaller conditions | property over generated input | REQ-9889 | `tests/crates/vlie-hir-queries-tests/tests/it/query_api/contracts.rs::contract_condition_depth_limit_keeps_smaller_conditions` |
//! | Equal structural instructions reuse the graph after a type edit | incremental recomputation | REQ-8538 | `tests/crates/vlie-hir-queries-tests/tests/it/flow_skeleton_internals.rs::type_only_edit_reuses_the_flow_skeleton` |
//! | Nested class ranges retain exact attribution when direct pointer lookup is unavailable | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/flow_skeleton_internals.rs::unmatched_anonymous_class_sweep_matches_each_nested_range` |
//! | Reachability falls back soundly when context exploration exceeds its budget | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/flow_skeleton_internals.rs::reachable_budget_exhaustion_falls_back_soundly_and_guards_cyclic_routes` |
//! | A call evaluates all arguments before invoking a lambda | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/query_api/flow.rs::invocation_occurs_after_all_call_arguments` |
//! | An expression type table retains interior holes and trims an empty suffix | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/inference_facts.rs::expression_type_slots_keep_holes_and_trim_only_the_suffix` |
//! | Type reference facts distinguish equally numbered arena IDs by their source | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/inference_facts.rs::explicit_type_sources_with_same_arena_index_do_not_alias` |
//! | A typed value without normal completion preserves its ports and adds its exceptional edge | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/inference_facts.rs::typed_flow_closes_normal_exit_and_adds_value_exception` |
//! | Local class type IDs reject cyclic enclosing class information | error path that no source file can reach | — | `tests/crates/vlie-hir-queries-tests/tests/it/body_invariants.rs::malformed_cyclic_arenas_terminate_without_panic` |
//! | Local class method addresses and member indices round-trip for overloads | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs::local_class_member_indices_round_trip_overloads_and_fields` |
//! | Anonymous class type and member identities resolve against their own creation | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs::anonymous_classes_keep_member_types_and_methods_with_their_own_creation` |
//! | Non-body class origins and missing members never produce a body address | error path that no source file can reach | — | `tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs::non_body_origins_and_missing_member_addresses_are_rejected` |
//! | Body-local class signatures preserve qualified parameterized outer types | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/query_api/java_body_signature.rs::java_body_class_signatures_preserves_parameterized_outer_qualifier` |
//! | A body address with no file yields an empty arena | error path that no source file can reach | REQ-2605 | `tests/crates/vlie-hir-queries-tests/tests/it/query_api/bodies_and_sites.rs::function_body_missing_file_returns_empty_arena` |
//! | Body-local declarations and their bodies are enumerated from all supported sites | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/body_invariants.rs::local_and_anonymous_classes_found_from_all_declaration_sites` |
//! | Deep Java syntax lowers on a default thread stack | property over generated input | REQ-9889 | `tests/crates/vlie-hir-queries-tests/tests/it/deep_nesting_default_stack.rs::java_lowering_survives_max_depth_nested_expressions_and_statements_on_default_stack` |
//! | Deep Kotlin syntax lowers on a default thread stack | property over generated input | REQ-9889 | `tests/crates/vlie-hir-queries-tests/tests/it/deep_nesting_default_stack.rs::kotlin_lowering_survives_max_depth_nested_expressions_and_statements_on_default_stack` |
//! | Invocation bounds and named argument placement decode to the correct effects | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/query_api/contracts.rs::invocation_bounds_and_named_arguments_decode_independently` |
//! | Invalid contract arguments and effects leave their valid neighbors intact | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/query_api/contracts.rs::malformed_invocation_effects_do_not_hide_a_valid_neighbor` |
//! | Boolean return conditions preserve grouping, negation, and commuted null tests | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/query_api/contracts.rs::boolean_conditions_preserve_or_not_and_commuted_null_tests` |
//! | Explicit getters are collected in declaration order while expression functions are skipped | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/query_api/contracts.rs::file_contracts_include_explicit_getters_and_skip_expression_functions` |
//! | Companion members shadow a star import only when a single lambda argument is applicable | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/contract_scope_shadowing.rs::companion_callable_type_and_member_shadow_star_import_only_when_applicable` |
//! | Repeated entry into the same shared finally route is idempotent | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/flow_skeleton_internals.rs::a_shared_finally_leaf_does_not_accumulate_duplicate_routes` |
//! | Raw Kotlin returns honor explicit labels and stop at function boundaries | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/query_api/flow_regions.rs::raw_kotlin_returns_select_labels_and_stop_at_function_boundaries` |
//! | Abrupt completion of finally abandons its pending return | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/query_api/flow_regions.rs::throwing_from_finally_abandons_a_pending_return` |
//! | Kotlin secondary constructors and accessor addresses select the actual declaration member indices | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs::kotlin_local_secondary_constructor_and_property_accessors_keep_member_indices` |
//! | Java inner field and initializer bodies preserve their explicit and implicit static context | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs::java_inner_static_initializers_fields_enum_constants_and_interface_fields` |
//! | Synthesized class methods are excluded from the list of written methods | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs::only_instance_member_classes_are_inner_and_synthesized_methods_are_excluded` |
//! | An invalid class-init address has no property value bodies | error path that no source file can reach | — | `tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs::class_init_property_value_lookup_rejects_non_init_missing_and_invalid_class_addresses` |
//! | Invalid body owners publish empty arenas and site tables | error path that no source file can reach | REQ-2605 | `tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs::invalid_annotations_script_and_constructor_addresses_return_empty_body` |
//! | Capture revalidation compares each independently relevant environment component | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/inference_facts.rs::each_capture_environment_component_participates_in_revalidation` |
//! | Typed facts isolate expression, pattern, binding and class identities | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/inference_facts.rs::typed_facts_distinguish_expression_binding_pattern_and_class_keys` |
//! | Implicit-return reads and capture values retain their own body owners | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/inference_facts.rs::implicit_return_read_and_capture_values_retain_their_body_owner` |
//! | Default constructor addresses name only Java classes that declare no constructor | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs::default_constructor_addresses_require_an_actual_java_class_without_a_constructor` |
//! | A stale anonymous-class forward-map identifier recovers from reverse source ranges | error path that no source file can reach | — | `tests/crates/vlie-hir-queries-tests/tests/it/flow_skeleton_internals.rs::stale_anonymous_creation_pointer_recovers_through_reverse_source_map` |
//! | Dangling block statements, tail expressions and default roots publish no flow points | error path that no source file can reach | — | `tests/crates/vlie-hir-queries-tests/tests/it/flow_skeleton_internals.rs::malformed_block_edges_and_defaults_do_not_create_phantom_flow_points` |
//! | Unresolved literal operands keep the remaining match paths and publish no operand points | error path | REQ-2601 | `tests/it/flow_recovery.rs::malformed_pattern_operands_keep_valid_match_paths` |
//! | A cyclic disjunction with no valid alternative preserves its arm and miss paths | error path | REQ-2601 | `tests/it/flow_recovery.rs::cyclic_match_pattern_with_no_valid_alternatives_keeps_arm_and_miss_paths` |
//! | Try regions omit dangling catches and cleanup from normal and abrupt routes | error path | REQ-8581 | `tests/it/flow_recovery.rs::dangling_try_catches_and_finally_do_not_create_exception_routes` |
//! | Missing required control operands preserve valid children without foreign points | error path | REQ-2601 | `tests/it/flow_recovery.rs::missing_required_control_operands_do_not_publish_foreign_points` |
//! | Missing optional control operands preserve valid normal, abrupt and invocation routes | error path | REQ-8581 | `tests/it/flow_recovery.rs::missing_optional_control_operands_preserve_valid_routes` |
//! | Match arms with invalid addresses leave the remaining default reachable | error path | REQ-2601 | `tests/it/flow_recovery.rs::malformed_match_arm_addresses_do_not_hide_the_written_default` |
//! | Only lexically visited calls assign receiver and lambda evaluation sites | pure data structure or algorithm | REQ-2603 | `tests/it/flow_recovery.rs::unused_arena_entries_cannot_own_live_receiver_or_lambda_evaluation` |
//! | All three safe-selector shapes evaluate their receiver once in cached and synthetic graphs | pure data structure or algorithm | REQ-2603 | `tests/it/query_api/flow.rs::safe_selector_does_not_evaluate_its_receiver_twice` |
//! | An absent safe selector preserves the receiver's evaluation and normal completion | error path | REQ-2603 | `tests/it/flow_recovery.rs::malformed_safe_selector_keeps_written_receiver_in_graph` |
//! | Top-level addresses require member zero and preserve an actual offset-zero declaration | error path that no source file can reach | REQ-2602 | `tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs::nonzero_top_level_function_and_property_addresses_do_not_lower_the_real_bodies` |
//! | Kotlin object-literal properties and accessors share their declared member slot | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs::kotlin_anonymous_property_accessors_keep_member_indices` |
//! | Invalid body-class type-parameter owners have no parameters | error path that no source file can reach | — | `tests/crates/vlie-hir-queries-tests/tests/it/local_class_lookup.rs::malformed_body_class_type_parameter_owners_do_not_claim_parameters` |
//! | Local Java record recovery ignores an illegal extends clause while retaining other signature types | error path | — | `tests/crates/vlie-hir-queries-tests/tests/it/query_api/java_body_signature.rs::record_recovery_ignores_illegal_extends_and_keeps_component_and_member_types` |
//! | Local enum and interface signatures preserve member and supertype names | pure data structure or algorithm | — | `tests/crates/vlie-hir-queries-tests/tests/it/query_api/java_body_signature.rs::local_enum_members_and_interface_supertype_are_part_of_the_signature` |
//! | An absent Java annotation value lowers to a missing expression with an empty recovery source node | error path | REQ-2606 | `tests/crates/vlie-hir-queries-tests/tests/it/annotation_value_recovery.rs::missing_annotation_value_retains_its_own_source_in_the_query_body` |
//! | Contract shadowing follows callable declarations and enclosing receiver chains in parsed Kotlin source | pure data structure or algorithm | REQ-2257 | `tests/crates/vlie-hir-queries-tests/tests/it/contract_scope_shadowing.rs::item_tree_callable_applicability_contract_shadowing` |
//! | Package and import applicability and invalid scope addresses are reflected in extracted effects | pure data structure or algorithm | REQ-2257 | `tests/crates/vlie-hir-queries-tests/tests/it/contract_scope_shadowing.rs::package_contract_import_and_invalid_scope_paths_are_decided_from_header` |
//! | Invalid inner body addresses have neither body nor declaration anchor. | error path that no source file can reach | REQ-2602 | `tests/it/query_api/bodies_and_sites.rs::invalid_inner_body_addresses_have_no_source_anchor` |
//! | Java literal initializer values decode their Unicode-escaped spelling. | pure data structure or algorithm | — | `tests/it/query_api/bodies_and_sites.rs::java_literal_initializers_use_translated_unicode_escapes` |
//! | A class with primary constructor properties leaves a neighboring top-level function independent of its position. | pure data structure or algorithm | REQ-8519 | `tests/it/query_api/body_members.rs::top_level_function_body_is_independent_of_primary_constructor_property_order` |

use std::sync::Arc;

pub mod bodies;
mod contracts;
pub mod flow;
mod inference;
mod java_body_class_signature;
mod local_anon_lookup;
mod lower;

pub use vlie_hir_model::{
    Annotated, AnnotationRef, AnonMethodInfo, AnonymousClassInfo, BinaryOp, Binding, BindingId,
    Body, BodyOwner, BodyScopes, BodySites, BodySourceMap, BodyWithSourceMap, CaseLabelRange,
    CaseLabelSite, CatchClause, CatchSite, ClassRefTarget, ConventionSite, ConventionSiteKind,
    CreationSite, CstPtr, DefId, DefKind, DetachedBody, ExplicitTypeArgument, Expr, ExprId,
    ExprSet, Facts, FileId, ForEachOp, FunctionLoc, FunctionSignature, HirNode, IMPLICIT_PARAMETER,
    ImplicitReceiver, ImplicitReceiverKind, ImplicitVariable, InnerBodies, InnerClass,
    InnerFieldInfo, InnerMember, InnerPropertyInfo, InnerStep, IntersectionCastSite,
    IntroductionRule, ItemLoc, JavaSites, JavacSite, KotlinSites, Label, LabelId, Literal,
    LiteralKind, LocalClassInfo, LocalClassScope, LocalClassSite, MISSING_NAME, MatchArm, MemberId,
    MethodRefSite, NarrowRoot, NarrowTarget, Narrowing, PackageName, ParameterlessLambda, Pat,
    PatId, Path, PatternIntroduction, PropertyReceiver, ResourceClose, ReturnScope, SafeSelector,
    SafeVarargsParameter, ScopeData, ScopeIdx, ScopeKind, SparseKey, SparseMap, SparseSet, Stmt,
    StmtId, SwitchCaseSite, TypeRef, UnaryOp, ValueAliases, WalkStep, WhenCase, counters,
    diagnostic_at, each_child, each_pat_expr, scopes, source_map, validate_body, walk_body,
};

pub use bodies::{
    annotation_sites, body_base_offset, body_offset_in_ancestor, body_syntax,
    class_init_property_values, declared_bodies, file_annotation_bodies, file_field_initializers,
    file_functions, inner_class_bodies,
};
pub use contracts::{file_contracts, function_contract};
pub use inference::{
    CapturedIt, ClassImplicitParams, CompoundAssignOperator, ExprTypeMap, ImplicitParam,
    ImplicitReturnRead, InferenceExtras, InferenceResult, InitializerFlow, LambdaReceiverEntry,
    LoopJump, NonLocalLoopJump, SchemaColumnSource, SchemaSources, SolvedTypeArgs, TypeName,
    TypeRefSource, TypedFlow,
};
pub use java_body_class_signature::{
    BodyClassSignaturePlace, BodyClassSignatureType, java_body_class_signatures,
};
pub use local_anon_lookup::{
    anonymous_class_type_id, class_type_params, declaring_body, inner_class_type_id,
    inner_member_function, inner_method_member, inner_method_owner_class, inner_method_type_params,
    is_inner_body_class, is_local_or_anonymous, local_class_item, local_class_type_id,
    local_or_anon_declared_methods, local_or_anon_member_field, local_or_anon_member_method,
    local_or_anon_member_type, local_or_anon_members, local_or_anon_methods,
    method_type_param_owner, method_type_param_owner_in_view,
};
pub use lower::{
    FieldInit, FieldInitBody, JavaFieldInitLowering, anonymous_method_item, declaring_function,
    function_declaration_node, inner_field_item, inner_member_item, inner_method_info,
    inner_property_item, is_default_constructor, is_enum_constant, is_initializer,
    is_static_inner_member, lower_detached_java_expression, lower_detached_kotlin_function,
    lower_kotlin_default,
};

inventory::submit! {
    vlie_hir_model::InnerMethodResolver {
        anonymous_method_item: lower::anonymous_method_item,
    }
}

/// The range of each declaration's name in `file`, indexed by the
/// [`vlie_item_tree::FileAstId`] the item tree gives the declaration.
///
/// A diagnostic in another file points here for a related location, such as
/// the method an override conflicts with (REQ-3420). The item tree holds no
/// ranges, so an edit that only moves a declaration leaves it unchanged; this
/// query alone reruns. A declaration with no name node maps to its own range.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn decl_name_ranges(
    db: &dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
) -> Arc<[rowan::TextRange]> {
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    vlie_item_tree::declaration_nodes(&root, file.language(db))
        .iter()
        .map(|node| {
            let range = node
                .children()
                .find(|c| {
                    matches!(
                        c.kind(),
                        vlie_syntax_kind::SyntaxKind::NAME | vlie_syntax_kind::SyntaxKind::KT_NAME
                    )
                })
                .map_or_else(|| node.text_range(), |name| name.text_range());
            vlie_parse_queries::positioning::significant_range(&root, range)
        })
        .collect()
}

// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blocker is `la_arena`: the
// body's arenas (`la_arena::Arena<T>`), its source map's back maps
// (`la_arena::ArenaMap<Idx<T>, V>`) and its ids (`ExprId`, `PatId`, `StmtId`,
// `BindingId`, `ScopeIdx`, each a `la_arena::Idx<T>`) are foreign types Salsa
// does not implement the trait for, which the orphan rule keeps this crate
// from doing. The requirement itself holds: an `Idx<T>` is a `u32` plus a
// `PhantomData<fn() -> T>` and holds no `T`, an `Arena<T>` or `ArenaMap` owns
// its elements, and every element is owned data, a `CstPtr` or an interned
// handle, so nothing borrows storage a later revision could replace.
/// The body `func` addresses, lowered from its file's tree: a member's or
/// top-level function's body, a default constructor's, an annotation body,
/// a member of a class declared inside a body, or, for a
/// [`BodyOwner::ClassInit`] address, a Kotlin class's initialization body.
/// Each address lowers to exactly one body, so the scope indices the body's
/// [`BodyScopes`] mint are valid against `function_body(db, func)` and no
/// other body. An address that names nothing lowers to the empty body.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn function_body<'db>(
    db: &'db dyn vlie_salsa::Db,
    func: FunctionLoc<'db>,
) -> Arc<BodyWithSourceMap<'db>> {
    let _stage = func.stage_span(db, "lowering", "function_body");
    use vlie_runtime::counters::AnalysisPhase;
    vlie_runtime::alloc_stats::measure_allocs(vlie_runtime::alloc_stats::Phase::Lower, || {
        vlie_runtime::phase_spans::phase_span(AnalysisPhase::ItemTree, || {
            let body = lower::lower_function_body(db, func);
            if func.owner(db) == BodyOwner::ClassInit && func.inner_path(db).is_none() {
                counters::CLASS_INIT_BODIES_LOWERED.incr();
            } else {
                counters::BODIES_LOWERED.incr();
            }
            counters::EXPRS_LOWERED.add(body.body.exprs.len() as u64);
            body
        })
    })
}

/// The syntax sites inference reads of [`function_body`]`(func)`, recorded
/// from the file's tree apart from the body (ADR-0862).
///
/// A reader of the body alone, such as scopes, navigation or flow, doesn't
/// pay for them: only a check that reads a site runs this, and the sites key
/// the body's own expression ids, since this reads that body.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blockers are foreign types
// Salsa does not implement the trait for, which the orphan rule keeps this
// crate from doing: the HIR ids that key the maps and sets of `BodySites`
// (`ExprId`, `PatId`, `BindingId`, each a `la_arena::Idx<T>`), and the
// `text_size::TextRange`, `TextSize` and `SmolStr` values beside them. An
// `Idx<T>` is a `u32` plus a `PhantomData<fn() -> T>` with no borrow, a
// `TextRange` or `TextSize` is plain offsets, a `SmolStr` is `'static` and
// owns its bytes, and every other value is an owned site record.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn body_sites<'db>(db: &'db dyn vlie_salsa::Db, func: FunctionLoc<'db>) -> Arc<BodySites<'db>> {
    let body = function_body(db, func);
    Arc::new(lower::record_sites(db, func, &body))
}

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn vlie_salsa::Db, budget: vlie_core::MemoBudget) {
    let Some(cap) = budget.capacity(128, 8) else {
        return;
    };
    function_body::set_lru_capacity(db, cap);
    contracts::set_memo_capacity(db, cap);
    body_sites::set_lru_capacity(db, cap);
    flow::set_memo_capacity(db, cap);
    decl_name_ranges::set_lru_capacity(db, cap);
    bodies::set_memo_capacity(db, cap);
}
