// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Owned HIR arenas, scopes, source maps, and lowering context.
//!
//! HIR core data model — [`Body`], [`Expr`], [`Pat`], [`Stmt`] arenas,
//! [`DefId`], [`FunctionLoc`], [`BodySourceMap`], [`BodyScopes`],
//! [`BodySites`], and shared lowering context for the Vlie platform.

//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Arena references remain valid and dangling references are rejected. | error path | REQ-2601 | `tests/it/arena_edge_cases.rs::validate_body_checks_nested_ids_and_side_tables` |
//! | Body owner accessors distinguish member, default constructor and annotation addresses. | pure data structure or algorithm | REQ-9107 | `tests/it/model_api.rs::body_owner_reads_back_from_function_loc` |
//! | An annotation wrapper preserves a call argument label. | pure data structure or algorithm | — | `tests/it/model.rs::call_argument_labels_follow_annotation_wrappers_and_exclude_explicit_labels` |
//! | Dangling annotation targets and cycles do not resolve a lambda. | error path | — | `tests/it/model.rs::annotated_lambda_rejects_cycles_and_dangling_inner_expression` |
//! | A return chooses the nearest label and cannot cross a function boundary. | pure data structure or algorithm | — | `tests/it/model.rs::returns_choose_nearest_label_and_cannot_cross_anonymous_function` |
//! | Work counters report each name and analysis phase. | pure data structure or algorithm | — | `tests/it/model.rs::lowering_work_counters_report_stable_phase_and_name` |
//! | Definition identity distinguishes kind, owner and member index. | pure data structure or algorithm | — | `tests/it/model.rs::definition_kind_distinguishes_members_even_with_same_owner_and_index` |
//! | A binary operation distinguishes its own completion from structural completion. | pure data structure or algorithm | — | `tests/it/model.rs::binary_value_production_distinguishes_operator_calls_from_structural_results` |
//! | Body addresses intern by owner and inner path. | pure data structure or algorithm | REQ-2604 | `tests/it/model.rs::function_address_interning_distinguishes_owner_and_inner_path` |
//! | Safe selectors distinguish property, method and invoke shapes. | pure data structure or algorithm | REQ-2603 | `tests/it/model.rs::safe_selector_classifies_property_method_and_function_invoke` |
//! | Source and report-only expressions preserve forward lookup. | pure data structure or algorithm | REQ-2602 | `tests/it/lowering.rs::absent_and_report_only_expressions_preserve_forward_source_lookup` |
//! | Declaration scopes publish names while synthetic bindings remain private. | pure data structure or algorithm | REQ-8366 | `tests/it/lowering.rs::declaration_scope_and_synthetic_bindings_have_distinct_lookup_rules` |
//! | Synthetic lets and loop tests record their corresponding side tables. | pure data structure or algorithm | — | `tests/it/lowering.rs::synthetic_let_and_loop_test_register_side_tables` |
//! | Integer literals preserve bits and overflow status. | pure data structure or algorithm | — | `tests/it/lowering.rs::kotlin_integer_literals_distinguish_signed_and_unsigned_overflow` |
//! | Annotation collectors keep header values in order and skip bodies. | pure data structure or algorithm | — | `tests/it/lowering.rs::annotation_collectors_skip_bodies_and_keep_java_nested_values` |
//! | Qualified narrowing targets have canonical receiver roots. | pure data structure or algorithm | — | `tests/it/narrow_target_identity.rs::narrowing_qualified_and_map_root_canonicalize_consistently` |
//! | Pattern alternatives detect irrefutability despite cycles and dangling ids. | error path | — | `tests/it/model.rs::irrefutable_patterns_handle_or_alternatives_and_invalid_indices` |
//! | Name lookup searches only enclosing scopes, nearest first. | pure data structure or algorithm | REQ-8366 | `tests/it/scope_index_algorithm.rs::nearest_enclosing_declaration_wins_and_siblings_are_apart` |
//! | An invalid scope index finds no declarations. | error path | — | `tests/it/scope_index_algorithm.rs::out_of_bounds_scope_finds_nothing` |
//! | The empty scope tree has a function root. | pure data structure or algorithm | — | `tests/it/scope_tree_algorithm.rs::empty_body_scopes_has_function_root` |
//! | A cyclic scope parent chain terminates. | error path | — | `tests/it/scope_tree_algorithm.rs::cyclic_parent_scope_terminates` |
//! | Java sites rebase both the range and preferred diagnostic position. | pure data structure or algorithm | REQ-2602 | `tests/it/model.rs::javac_sites_rebase_both_range_and_preferred_position` |
//! | Source pointers outside the supplied root do not resolve. | error path | REQ-2602 | `tests/it/arena_edge_cases.rs::cst_ptr_to_node_returns_none_for_out_of_range_root` |
//! | Shifting diagnostics keeps related locations anchored. | pure data structure or algorithm | REQ-2602 | `tests/it/model_api.rs::body_diagnostic_projection_preserves_related_location` |
//! | Sparse maps retain the latest value in key order. | property over generated input | — | `tests/it/model.rs::sparse_map_matches_ordered_last_write_model_for_generated_entries` |
//! | Sparse sets and expression sets sort and deduplicate keys. | pure data structure or algorithm | — | `tests/it/model.rs::sparse_and_expression_sets_are_sorted_unique_and_handle_absent_keys` |
//! | A property lookup selects the first declaration and tests exact identity. | pure data structure or algorithm | — | `tests/it/model.rs::property_lookup_returns_first_declaration_and_membership_uses_identity` |
//! | Parameter defaults are visited before the root. | pure data structure or algorithm | REQ-2909 | `tests/it/walk.rs::default_roots_precede_body_and_unreachable_nodes_are_not_visited` |
//! | Nested binary expressions complete each child before the next sibling. | pure data structure or algorithm | REQ-2909 | `tests/it/walk.rs::nested_binary_enters_and_exits_in_source_order` |
//! | A block exits only after each statement and tail exits. | pure data structure or algorithm | REQ-2910 | `tests/it/walk.rs::block_lets_and_tail_complete_before_following_siblings` |
//! | Call receivers and arguments are visited in order. | pure data structure or algorithm | REQ-2909 | `tests/it/walk.rs::call_receiver_and_arguments_are_ordered` |
//! | Qualified creations visit their outer instance before arguments. | pure data structure or algorithm | REQ-2909 | `tests/it/walk.rs::qualified_creations_enter_outer_before_arguments` |
//! | Match conditions precede the guard and arm. | pure data structure or algorithm | REQ-2910 | `tests/it/walk.rs::match_pattern_guard_and_arm_are_ordered` |
//! | A malformed cyclic pattern visits its literal once. | error path | — | `tests/it/walk.rs::cyclic_pattern_with_dangling_child_visits_literal_once` |
//! | Pattern expression projection omits foreign literal IDs and retains valid siblings in order. | error path | REQ-2601 | `tests/it/walk.rs::pattern_expression_projection_omits_foreign_literal_ids` |
//! | A dangling safe selector leaves its valid receiver visible to the walk. | error path | REQ-2603 | `tests/it/walk.rs::dangling_safe_selector_does_not_hide_the_receiver_from_walk` |
//! | Narrowing prefix replacement preserves a canonical property path. | pure data structure or algorithm | — | `tests/it/narrow_target_identity.rs::narrowing_prefix_replacement_preserves_only_the_remaining_segments` |
//! | Safe-call and when subjects are visited once. | pure data structure or algorithm | REQ-2603 | `tests/it/walk.rs::safe_call_and_when_subject_are_evaluated_once` |
//! | Direct children keep operand order throughout expression variants. | pure data structure or algorithm | REQ-2909 | `tests/it/walk.rs::direct_child_order_covers_unary_binary_and_control_operands` |
//! | Lambda defaults precede the body and annotation arguments follow the owner. | pure data structure or algorithm | REQ-2910 | `tests/it/walk.rs::lambda_defaults_and_annotation_arguments_follow_their_owner` |
//! | Creation positions and nested diagnostic ranges rebase together. | pure data structure or algorithm | REQ-2602 | `tests/it/sites.rs::creation_rebase_moves_nested_sites_with_optional_braces_and_positions` |
//! | Written type sites retain their order and type identity after rebasing. | pure data structure or algorithm | REQ-2602 | `tests/it/sites.rs::written_type_sites_keep_order_and_type_identity_during_rebase` |
//! | Java variable and switch site ranges rebase without changing arena identities. | pure data structure or algorithm | REQ-2602 | `tests/it/sites.rs::java_variable_and_switch_sites_rebase_without_changing_arena_ids` |
//! | Missing local class sites remain absent for either language. | pure data structure or algorithm | — | `tests/it/sites.rs::local_class_scope_keeps_missing_java_or_kotlin_declarations_absent` |
//! | A parameterless lambda links to its own or its enclosing body's lambda. | pure data structure or algorithm | — | `tests/it/sites.rs::kotlin_parameterless_lambda_links_distinguish_own_and_enclosing_bodies` |
//! | Qualified names stop at malformed, cyclic and non-name receivers. | error path | — | `tests/it/sites.rs::qualified_java_names_stop_at_non_names_cycles_and_dangling_indices` |
//! | Removing inactive scope bindings rebuilds lookup without mutating the original tree. | pure data structure or algorithm | — | `tests/it/scope_tree_algorithm.rs::removing_inactive_scope_bindings_rebuilds_lookup_without_mutating_original` |
//! | Local functions remain visible to call lookup while variable lookup skips them. | pure data structure or algorithm | — | `tests/it/scope_tree_algorithm.rs::local_function_is_visible_to_calls_but_not_variable_lookup` |
//! | Literal overflow side tables cannot index foreign expressions. | error path | REQ-2601 | `tests/it/arena_edge_cases.rs::overflowing_literal_side_table_rejects_foreign_expression_ids` |
//! | Optional expression, pattern, statement and label edges are checked against their arenas. | error path | REQ-2601 | `tests/it/arena_edge_cases.rs::validator_rejects_dangling_optional_expression_and_label_edges` |
//! | Pattern and statement references are independently validated. | error path | REQ-2601 | `tests/it/arena_edge_cases.rs::validator_checks_pattern_and_statement_references_in_separate_arenas` |
//! | An invalid file base cannot overflow during pointer resolution. | error path | REQ-2602 | `tests/it/arena_edge_cases.rs::cst_pointer_with_out_of_file_base_and_range_does_not_overflow` |
//! | Safe-call classification rejects foreign receiver and function IDs. | error path | REQ-2603 | `tests/it/model.rs::safe_selector_rejects_foreign_receivers_and_function_values` |
//! | Scope indices agree with a generated parent-walk oracle. | property over generated input | REQ-8366 | `tests/it/scope_index_algorithm.rs::indexed_scope_lookup_matches_a_parent_walk_across_branches` |
//! | Switch label scope nesting preserves preceding declarations. | pure data structure or algorithm | REQ-8366 | `tests/it/lowering.rs::switch_label_scopes_are_nested_under_current_declarations` |
//! | Unlowered capture names include string template references and escaped identifiers. | pure data structure or algorithm | — | `tests/it/lowering.rs::unlowered_capture_names_include_template_reads_and_escaped_identifiers` |
//! | Only a final modifier makes a pattern variable immutable. | pure data structure or algorithm | — | `tests/it/lowering.rs::final_pattern_modifier_is_distinct_from_ordinary_or_annotated_patterns` |
//! | Qualified narrowing roots retain the identity of captured locals and receivers. | pure data structure or algorithm | — | `tests/it/narrow_target_identity.rs::root_identity_distinguishes_captured_places_receivers_and_implicit_parameters` |
//! | Source lookup round-trips nodes at the current declaration base. | pure data structure or algorithm | REQ-2602 | `tests/it/source_ranges.rs::syntax_mappings_move_with_declaration_and_preserve_missing_entries` |
//! | All source sites rebase with their declaration. | pure data structure or algorithm | REQ-2602 | `tests/it/source_ranges.rs::source_metadata_rebases_pointers_positions_and_ranges_together` |
//! | Synthetic diagnostic receivers resolve to written source. | pure data structure or algorithm | REQ-2602 | `tests/it/source_ranges.rs::diagnostics_follow_synthetic_receivers_to_written_origins` |
//! | Inner body source sites keep their member addresses through rebasing. | pure data structure or algorithm | REQ-2602 | `tests/it/source_ranges.rs::inner_body_sites_rebase_method_field_initializer_accessors_and_annotations` |
//! | All body-header arena references are checked. | error path | REQ-2601 | `tests/it/body_model_validation.rs::validator_rejects_all_foreign_body_header_references` |
//! | Java diagnostic positions rebase with their individual source roles. | pure data structure or algorithm | REQ-2602 | `tests/it/sites.rs::java_diagnostic_sites_keep_distinct_selection_argument_throw_and_class_literal_positions` |
//! | Kotlin syntax sites preserve local-class and lambda identities during rebase. | pure data structure or algorithm | REQ-2602 | `tests/it/sites.rs::kotlin_site_rebase_keeps_qualifiers_and_class_lambda_identity` |
//! | Top-level body addresses require member zero and the declaration's owner. | error path | REQ-9107 | `tests/it/model.rs::top_level_body_addresses_require_member_zero_and_matching_owner` |
//! | Block-end recovery uses only the last byte in a nonempty range. | error path | REQ-2602 | `tests/it/source_ranges.rs::final_byte_of_a_recovered_block_never_leaves_its_range` |
//! | Cyclic edges do not repeat an active node; shared nodes keep their source-order visits. | error path | REQ-2909 | `tests/it/walk.rs::walk_skips_active_cycles_but_preserves_shared_child_occurrences` |
//! | Dangling HIR edges do not enter a walk. | error path | REQ-2910 | `tests/it/walk.rs::walk_ignores_dangling_expression_and_statement_edges` |
//! | A zero-width recovery pointer resolves between written tokens. | error path | REQ-2602 | `tests/it/source_ranges.rs::empty_recovery_pointer_resolves_between_written_tokens` |
//! | Distinct zero-width recovery kinds at one offset resolve individually. | error path | REQ-2602 | `tests/it/source_ranges.rs::empty_recovery_pointers_distinguish_sibling_kinds_at_same_offset` |
//! | An unrepresentable source offset yields absent or empty file projections. | error path that no source file can reach | REQ-2602 | `tests/it/source_ranges.rs::unrepresentable_source_ranges_do_not_overflow_file_projections` |
//! | Each narrowing root round-trips through mapping, and absent mappings remain absent. | pure data structure or algorithm | — | `tests/it/narrow_target_identity.rs::narrowing_root_mapping_preserves_every_root_variant_and_rejects_missing_maps` |
//! | A pointered synthetic binding has source identity without a lexical name. | error path | REQ-8366 | `tests/it/lowering.rs::synthetic_binding_with_pointer_records_syntax_without_publishing_a_name` |
//! | A dangling safe-call operand produces only the arena violation. | error path | REQ-2601 | `tests/it/model_api.rs::safe_call_validation_reports_only_dangling_operands_when_their_shape_is_unknown` |

pub mod binding;
pub mod call_labels;
pub mod counters;
pub mod def_id;
pub mod expr;
pub mod function_loc;
pub mod lower;
pub mod narrowing;
pub mod pat;
mod scope_index;
pub mod scopes;
pub mod sites;
pub mod source_map;
pub mod sparse;
pub mod stmt;
pub mod validate;
pub mod walk;

pub use binding::{AnnotationRef, Binding, CatchClause, Label, MatchArm};
pub use call_labels::ReturnScope;
pub use def_id::{DefId, DefKind, MemberId};
pub use expr::{
    BinaryOp, ClassRefTarget, Expr, ForEachOp, FunctionSignature, Literal, LiteralKind,
    MISSING_NAME, Path, UnaryOp,
};
pub use function_loc::{
    Annotated, BodyOwner, FunctionLoc, InnerClass, InnerMember, InnerMethodResolver, InnerStep,
};
pub use narrowing::{
    Facts, NarrowRoot, NarrowTarget, Narrowing, PropertyReceiver, ValueAliases, WhenCase,
};
pub use pat::Pat;
pub use scopes::{
    BodyScopes, ImplicitReceiver, ImplicitReceiverKind, IntroductionRule, PatternIntroduction,
    ScopeData, ScopeIdx, ScopeKind,
};
pub use sites::{
    BodySites, CaseLabelRange, CaseLabelSite, CatchSite, CreationSite, ExplicitTypeArgument,
    IMPLICIT_PARAMETER, ImplicitVariable, IntersectionCastSite, JavaSites, JavacSite, KotlinSites,
    LocalClassScope, LocalClassSite, MethodRefSite, ParameterlessLambda, SafeVarargsParameter,
    SwitchCaseSite,
};
pub use source_map::{
    BodySourceMap, ConventionSite, ConventionSiteKind, CstPtr, ResourceClose, diagnostic_at,
};
pub use sparse::{SparseKey, SparseMap, SparseSet};
pub use stmt::Stmt;
pub use validate::validate_body;
pub use walk::{HirNode, WalkStep, each_child, each_pat_expr, walk_body};

pub use vlie_core::FileId;
pub use vlie_declaration_types::ItemLoc;
pub use vlie_item_tree::{PackageName, TypeRef};

use la_arena::{Arena, ArenaMap};
use std::sync::Arc;
use text_size::TextSize;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, TypeId};

/// Arena index of an [`Expr`] within a [`Body`].
pub type ExprId<'db> = la_arena::Idx<Expr<'db>>;
/// Arena index of a [`Pat`] within a [`Body`].
pub type PatId<'db> = la_arena::Idx<Pat<'db>>;
/// Arena index of a [`Stmt`] within a [`Body`].
pub type StmtId<'db> = la_arena::Idx<Stmt<'db>>;
/// Arena index of a [`Binding`] within a [`Body`].
pub type BindingId<'db> = la_arena::Idx<Binding<'db>>;
/// Arena index of a [`Label`] within a [`Body`].
pub type LabelId = la_arena::Idx<Label>;

/// A set of a body's expressions, kept sorted, so asking whether an
/// expression is in it is a binary search rather than a scan: the CFG
/// builder, flow diagnostics and inference ask it for each loop, statement or
/// call of a body, which a scan would make cost the body's size each time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExprSet<'db>(Box<[ExprId<'db>]>);

impl<'db> ExprSet<'db> {
    /// Whether `expr` is in the set.
    pub fn contains(&self, expr: &ExprId<'db>) -> bool {
        self.0.binary_search(expr).is_ok()
    }

    /// Iterates over the expression ids stored in this set in sorted order.
    pub fn iter(&self) -> impl Iterator<Item = ExprId<'db>> + '_ {
        self.0.iter().copied()
    }
}

impl<'db> From<Vec<ExprId<'db>>> for ExprSet<'db> {
    fn from(mut exprs: Vec<ExprId<'db>>) -> Self {
        exprs.sort_unstable();
        exprs.dedup();
        Self(exprs.into_boxed_slice())
    }
}

/// Arena-based lowered body of a function, initializer, accessor, or script.
#[derive(Clone, Default, PartialEq)]
pub struct Body<'db> {
    /// Lowered expression arena.
    pub exprs: Arena<Expr<'db>>,
    /// Lowered pattern arena.
    pub pats: Arena<Pat<'db>>,
    /// Lowered statement arena.
    pub stmts: Arena<Stmt<'db>>,
    /// Lowered binding arena.
    pub bindings: Arena<Binding<'db>>,
    /// Lowered label arena.
    pub labels: Arena<Label>,
    /// Parameter patterns in declaration order.
    pub params: Box<[PatId<'db>]>,
    /// Typed Kotlin context parameters, supplied by context rather than
    /// the positional argument list.
    pub context_params: Box<[(PatId<'db>, TypeRef)]>,
    /// The default value of each Kotlin parameter of `params` that has one,
    /// in order. It is evaluated before `body_expr`, in a call that omits the
    /// argument, and sees the parameters.
    pub param_defaults: Box<[(PatId<'db>, ExprId<'db>)]>,
    /// The element values of the annotations on the declarations the body
    /// makes: its locals, its lambdas' parameters and its local classes, and
    /// the inner class member it is the body of. A constant expression each,
    /// evaluated by no run, so flow analysis never sees them.
    pub annotation_values: Box<[ExprId<'db>]>,
    /// The bindings a Kotlin class initialization gives the member properties
    /// it initializes, and the body of a delegated property the property. No
    /// scope publishes them: a name of one resolves to the member, and
    /// [`Body::property_named`] finds the binding. Sorted by name, those of
    /// one name in declaration order, so a lookup is a binary search rather
    /// than a scan for each name the initialization reads.
    pub properties: Box<[BindingId<'db>]>,
    /// The primary constructor's parameters that declare a property of the
    /// class, in source order, in a body that binds them.
    pub constructor_properties: Box<[BindingId<'db>]>,
    /// The `lateinit` locals of a Kotlin body, in source order. A read of one
    /// before it is assigned throws at run time, so no flow analysis has to
    /// show that it is assigned.
    pub lateinit_locals: Box<[BindingId<'db>]>,
    /// The simple name of the class whose initialization the body is, which
    /// `this@Name` names the instance by. `None` for any other body.
    pub initialized_class: Option<smol_str::SmolStr>,
    /// `field`, in the body of a Kotlin accessor that reads or writes the
    /// property's backing field.
    pub backing_field: Option<BindingId<'db>>,
    /// The Kotlin calls that run a constructor on the instance under
    /// construction: the superclass's of a class header, the one a secondary
    /// constructor delegates to, and an enum entry's, each with the class it
    /// is a constructor of as written. It creates no other instance, so a
    /// rule about what may be instantiated doesn't apply to it.
    pub constructor_delegations: Box<[(ExprId<'db>, TypeRef)]>,
    /// `Some(id)` when the function has a body; `None` for abstract / interface / native /
    /// `expect` / Kotlin primary constructors and other declaration-only functions.
    /// `None` is the correct representation — `Expr::Missing` is reserved for genuine
    /// lowering failures where a body was expected but could not be produced.
    pub body_expr: Option<ExprId<'db>>,
    /// One entry per anonymous class / object-literal expression lowered in
    /// this body, in document order. `Expr::NewAnonymous::anonymous_type_id`
    /// for the Nth anonymous class carries `DeclOrigin::Anonymous { anon_index: N, .. }`,
    /// so `anonymous_classes[N]` is always the matching entry.
    pub anonymous_classes: Box<[AnonymousClassInfo]>,
    /// One entry per local class declaration (`class Foo { }` inside a Java method body)
    /// encountered during lowering, in document order.
    /// Local classes are items, not expressions; they are not emitted as statements.
    /// Type inference uses this list to resolve `new Foo()` expressions to the local type.
    pub local_classes: Box<[LocalClassInfo]>,
    /// `ExprId`s of the `ForUpdate` clause's statement-expressions for every basic
    /// `for (init; cond; update) body` lowered in this function.
    pub for_update_exprs: ExprSet<'db>,
    /// `ExprId`s of the synthetic `if (!cond) break` tests that `while`,
    /// `do`/`while` and basic `for` desugar their condition into.
    pub loop_condition_tests: ExprSet<'db>,
    /// The expression of every Java expression statement (JLS 14.8), the
    /// items of a basic `for`'s init and update lists included.
    pub statement_exprs: ExprSet<'db>,
    /// Integer literal expressions whose source text exceeded the signed
    /// (`Long.MAX_VALUE`) or unsigned (`ULong.MAX_VALUE`) range.
    pub overflowing_literals: ExprSet<'db>,
    /// The `let` statement that declares each local whose pattern is a plain
    /// binding, so a reader of one local's declaration finds it without
    /// scanning the body's statements.
    pub local_declarations: ArenaMap<BindingId<'db>, StmtId<'db>>,
}

/// How the selector of an [`Expr::SafeCall`] uses the value of its receiver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafeSelector<'a, 'db> {
    /// `x?.p`: a read of a member of `x`.
    Property,
    /// `x?.f(a)`: a call of a member of `x` with `args`.
    Method {
        /// Positional argument expressions.
        args: &'a [ExprId<'db>],
    },
    /// `x?.(f)(a)`: a call named `invoke` on the value `function`. Its first
    /// argument `receiver` is an [`Expr::NotNullAssert`] of `x`, and `args`
    /// holds the others.
    Invoke {
        /// Functional receiver expression.
        function: ExprId<'db>,
        /// Not-null-asserted safe-call receiver expression.
        receiver: ExprId<'db>,
        /// Remaining invoke arguments.
        args: &'a [ExprId<'db>],
    },
}

impl<'db> Body<'db> {
    /// The shape of `call`, the selector of a safe call on `receiver`. `None`
    /// when `call` has none of the shapes of [`SafeSelector`], or when an id
    /// that decides the shape is outside [`Body::exprs`].
    pub fn safe_selector(
        &self,
        receiver: ExprId<'db>,
        call: ExprId<'db>,
    ) -> Option<SafeSelector<'_, 'db>> {
        let expr = |id: ExprId<'db>| {
            let in_range = (id.into_raw().into_u32() as usize) < self.exprs.len();
            in_range.then(|| &self.exprs[id])
        };
        expr(receiver)?;
        match expr(call)? {
            Expr::FieldAccess { receiver: read, .. } if *read == receiver => {
                Some(SafeSelector::Property)
            }
            Expr::Call {
                receiver: Some(target),
                args,
                ..
            } if *target == receiver => Some(SafeSelector::Method { args }),
            Expr::Call {
                receiver: Some(function),
                method_name,
                args,
                ..
            } if method_name == "invoke" => {
                expr(*function)?;
                let (&first, rest) = args.split_first()?;
                match expr(first)? {
                    Expr::NotNullAssert(passed) if *passed == receiver => {
                        Some(SafeSelector::Invoke {
                            function: *function,
                            receiver: first,
                            args: rest,
                        })
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The expressions evaluated from the top of the body, in order: each
    /// parameter's default value, then the body's own expression.
    pub fn roots(&self) -> impl Iterator<Item = ExprId<'db>> + '_ {
        self.param_defaults
            .iter()
            .map(|&(_, default)| default)
            .chain(self.body_expr)
    }

    /// The element values of every annotation in the body: those on
    /// declarations, then those on Kotlin expressions.
    pub fn annotation_arguments(&self) -> impl Iterator<Item = ExprId<'db>> + '_ {
        let on_expressions = self.exprs.iter().filter_map(|(_, expr)| match expr {
            Expr::Annotated { annotations, .. } => Some(annotations),
            _ => None,
        });
        self.annotation_values.iter().copied().chain(
            on_expressions
                .flatten()
                .flat_map(|annotation| annotation.arguments.iter().copied()),
        )
    }

    /// Whether a switch or when pattern covers its selector without a type
    /// decision. A default merged into an `Or` of case labels is irrefutable.
    pub fn pattern_is_irrefutable(&self, pat: PatId<'db>) -> bool {
        if (pat.into_raw().into_u32() as usize) >= self.pats.len() {
            return false;
        }
        match &self.pats[pat] {
            Pat::Wild | Pat::Bind { subpat: None, .. } => return true,
            Pat::Or(_) => {}
            _ => return false,
        }
        let mut pending = vec![pat];
        let mut visited = rustc_hash::FxHashSet::default();
        while let Some(pat) = pending.pop() {
            if (pat.into_raw().into_u32() as usize) >= self.pats.len() || !visited.insert(pat) {
                continue;
            }
            match &self.pats[pat] {
                Pat::Wild | Pat::Bind { subpat: None, .. } => return true,
                Pat::Or(parts) => pending.extend(parts.iter().copied()),
                _ => {}
            }
        }
        false
    }

    /// The class whose constructor the call `expr` runs on the instance under
    /// construction, as written.
    pub fn delegated_class(&self, expr: ExprId<'db>) -> Option<&TypeRef> {
        self.constructor_delegations
            .iter()
            .find(|(call, _)| *call == expr)
            .map(|(_, class)| class)
    }

    /// The binding of the member property `name` this body initializes, the
    /// first one when several have the name.
    pub fn property_named(&self, name: &str) -> Option<BindingId<'db>> {
        let name_of = |binding: BindingId<'db>| {
            let in_range = (binding.into_raw().into_u32() as usize) < self.bindings.len();
            in_range.then(|| self.bindings[binding].name.as_str())
        };
        let at = self
            .properties
            .partition_point(|&b| name_of(b).is_some_and(|n| n < name));
        let &binding = self.properties.get(at)?;
        (name_of(binding) == Some(name)).then_some(binding)
    }

    /// Whether `binding` is one of the member properties this body
    /// initializes.
    pub fn is_property(&self, binding: BindingId<'db>) -> bool {
        if (binding.into_raw().into_u32() as usize) >= self.bindings.len() {
            return false;
        }
        let key = |b: BindingId<'db>| {
            let in_range = (b.into_raw().into_u32() as usize) < self.bindings.len();
            in_range.then(|| (self.bindings[b].name.as_str(), b))
        };
        let wanted = (self.bindings[binding].name.as_str(), binding);
        self.properties
            .binary_search_by(|&b| key(b).cmp(&Some(wanted)))
            .is_ok()
    }
}

/// Lowering-time record of one method (or constructor) declared inside an
/// anonymous class or object literal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnonMethodInfo {
    /// Simple name (e.g. `"run"`).
    pub name: smol_str::SmolStr,
    /// Points to the method declaration node (`METHOD_DECL` / `KT_FUN_DECL`).
    pub cst_ptr: CstPtr,
    /// Whether this Kotlin function uses an `= expr` expression body.
    pub has_expression_body: bool,
}

impl AnonMethodInfo {
    /// Whether it is a constructor, Java's or a Kotlin secondary one.
    pub fn is_constructor(&self) -> bool {
        matches!(
            self.cst_ptr.kind,
            vlie_syntax_kind::SyntaxKind::CONSTRUCTOR_DECL
                | vlie_syntax_kind::SyntaxKind::KT_SECONDARY_CONSTRUCTOR
        )
    }
}

/// Lowering-time record of one variable a Java field declaration of an
/// anonymous or local class declares, or of a constant of a local enum, whose
/// initializer is a body of its own addressed by [`InnerMember::Field`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InnerFieldInfo {
    /// The variable's simple name.
    pub name: smol_str::SmolStr,
    /// Points to the `FIELD_DECL` or `ENUM_CONSTANT` node that declares it.
    pub cst_ptr: CstPtr,
}

/// Lowering-time record of one property a Kotlin class body inside a body
/// declares, whose value and accessors are bodies of their own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InnerPropertyInfo {
    /// The property's simple name.
    pub name: smol_str::SmolStr,
    /// Points to the `KT_PROPERTY_DECL` node.
    pub cst_ptr: CstPtr,
    /// Whether the property's initializer or delegate determines its omitted type.
    pub implicit_value: bool,
    /// The range of its getter with a body, [`InnerMember::Accessor`].
    pub getter: Option<rowan::TextRange>,
    /// The range of its setter with a body.
    pub setter: Option<rowan::TextRange>,
}

impl InnerPropertyInfo {
    /// Whether the property implements a getter of its own.
    pub fn has_getter(&self) -> bool {
        self.getter.is_some()
    }
}

/// The bodies an anonymous or local class declares besides its methods: a
/// Java field's initializer and initializer block each, a Kotlin property's
/// value and accessors, in document order, and a Kotlin class's
/// initialization.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InnerBodies {
    /// One entry per variable the class's field declarations declare, then
    /// one per constant of an enum, indexed by [`InnerMember::Field`].
    pub fields: Box<[InnerFieldInfo]>,
    /// Points to each `INITIALIZER` node, indexed by
    /// [`InnerMember::Initializer`].
    pub initializers: Box<[CstPtr]>,
    /// One entry per Kotlin property, indexed by [`InnerMember::Property`].
    pub properties: Box<[InnerPropertyInfo]>,
    /// The range of each part of the class that creating a Kotlin instance
    /// runs, in that order, which together are the one body
    /// [`InnerMember::ClassInit`] names. Empty when there is none.
    pub class_init: Box<[rowan::TextRange]>,
    /// The range of each annotation whose values are in the one body
    /// [`InnerMember::Annotations`] names. Empty when there is none.
    pub annotations: Box<[rowan::TextRange]>,
}

impl InnerBodies {
    /// Shifts all stored syntax ranges to be relative to `base`.
    fn make_relative(&mut self, base: rowan::TextSize) {
        for field in &mut self.fields {
            field.cst_ptr.make_relative(base);
        }
        for ptr in &mut self.initializers {
            ptr.make_relative(base);
        }
        for property in &mut self.properties {
            property.cst_ptr.make_relative(base);
            if let Some(range) = &mut property.getter {
                *range -= base;
            }
            if let Some(range) = &mut property.setter {
                *range -= base;
            }
        }
        for range in &mut self.class_init {
            *range -= base;
        }
        for range in &mut self.annotations {
            *range -= base;
        }
    }

    /// Each body of a class with these bodies and `methods`, but a default
    /// constructor, with the range of the source it is lowered from: the
    /// methods and constructors, the field initializers, the initializer
    /// blocks, each part of a Kotlin class's initialization, the accessors,
    /// then the annotations on the declarations that are none of these.
    pub fn sites_at(
        &self,
        methods: &[AnonMethodInfo],
        body_base: rowan::TextSize,
    ) -> impl Iterator<Item = (InnerMember, rowan::TextRange)> {
        let methods = (0..)
            .zip(methods)
            .map(|(i, method)| (InnerMember::Method(i), method.cst_ptr.range));
        let fields = (0..)
            .zip(&self.fields)
            .map(|(i, field)| (InnerMember::Field(i), field.cst_ptr.range));
        let initializers = (0..)
            .zip(&self.initializers)
            .map(|(i, ptr)| (InnerMember::Initializer(i), ptr.range));
        let class_init = self
            .class_init
            .iter()
            .map(|&part| (InnerMember::ClassInit, part));
        let accessors = (0..).zip(&self.properties).flat_map(|(property, info)| {
            [(info.getter, false), (info.setter, true)]
                .into_iter()
                .filter_map(move |(range, setter)| {
                    Some((InnerMember::Accessor { property, setter }, range?))
                })
        });
        methods
            .chain(fields)
            .chain(initializers)
            .chain(class_init)
            .chain(accessors)
            .chain(
                self.annotations
                    .iter()
                    .map(|&annotation| (InnerMember::Annotations, annotation)),
            )
            .filter_map(move |(member, range)| Some((member, range.checked_add(body_base)?)))
    }
}

/// Lowering-time record of a named local class declared inside a method body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalClassInfo {
    /// The simple class name (e.g. `"SneakyThrower"`).
    pub name: smol_str::SmolStr,
    /// Points to the `CLASS_DECL` node in the CST.
    pub declaration_site: CstPtr,
    /// Methods and constructors declared inside the local class body, in
    /// document order; a constructor's `cst_ptr` is a `CONSTRUCTOR_DECL`.
    pub methods: Box<[AnonMethodInfo]>,
    /// The field initializers and initializer blocks of the class body.
    pub bodies: InnerBodies,
    /// `None` for a class declared directly in a method body; `Some(i)` for
    /// a member type of the entry at index `i`.
    pub parent_local_index: Option<u32>,
    /// `Some(i)` for a member type of the anonymous class at index `i` of
    /// the same body's `anonymous_classes`, `None` otherwise.
    pub parent_anonymous_index: Option<u32>,
    /// The class's own declared type parameters, in declaration order.
    pub type_params: Box<[vlie_item_tree::TypeParam]>,
    /// `extends` clause, for a local `class` only.
    pub superclass: Option<TypeRef>,
    /// `implements` clause (plus, for a local `interface`, its own `extends`
    /// list).
    pub interfaces: Box<[TypeRef]>,
    /// Which kind of class it declares.
    pub kind: vlie_item_tree::ClassKind,
}

/// Lowering-time record of one anonymous class or object-literal expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnonymousClassInfo {
    /// Primary supertype written on the creation expression.
    pub base_type: TypeRef,
    /// Additional supertypes listed on a Kotlin object expression.
    pub other_supertypes: Box<[TypeRef]>,
    /// Whether a Java creation writes `base_type`'s arguments as a diamond.
    pub diamond: bool,
    /// Whether a Java creation is qualified (`outer.new Inner() {}`).
    pub qualified: bool,
    /// CST pointer to the creation expression or enum constant.
    pub declaration_site: Option<CstPtr>,
    /// Methods and constructors declared in document order inside the body.
    pub methods: Box<[AnonMethodInfo]>,
    /// The field initializers and initializer blocks of the class body.
    pub bodies: InnerBodies,
}

impl AnonymousClassInfo {
    /// Whether this is the class body of a Java enum constant, which extends
    /// the constant's own enum (JLS 8.9.1).
    pub fn is_enum_constant_body(&self) -> bool {
        self.declaration_site
            .as_ref()
            .is_some_and(|site| site.kind == vlie_syntax_kind::SyntaxKind::ENUM_CONSTANT)
    }
}

/// Lowered HIR [`Body`] paired with its [`BodySourceMap`] and [`BodyScopes`].
#[derive(Clone, PartialEq)]
pub struct BodyWithSourceMap<'db> {
    /// Lowered HIR body.
    pub body: Body<'db>,
    /// Bidirectional CST ↔ HIR source map.
    pub source_map: BodySourceMap<'db>,
    /// Scope tree built during lowering.
    pub scopes: BodyScopes<'db>,
}

impl BodyWithSourceMap<'_> {
    /// Shifts all stored source-map and inner-class syntax pointers to be
    /// relative to `base`.
    pub fn make_relative(&mut self, base: rowan::TextSize) {
        if base == rowan::TextSize::default() {
            return;
        }
        self.source_map.make_relative(base);
        for class in &mut self.body.local_classes {
            class.declaration_site.make_relative(base);
            for method in &mut class.methods {
                method.cst_ptr.make_relative(base);
            }
            class.bodies.make_relative(base);
        }
        for class in &mut self.body.anonymous_classes {
            if let Some(ptr) = &mut class.declaration_site {
                ptr.make_relative(base);
            }
            for method in &mut class.methods {
                method.cst_ptr.make_relative(base);
            }
            class.bodies.make_relative(base);
        }
    }
}

/// A lowered body whose ids no query of its function shares, with the
/// syntax sites that inference reads of it. Its ranges are those of the tree
/// it was lowered from.
#[derive(Clone)]
pub struct DetachedBody<'db> {
    /// The body, its source map and its scopes.
    pub body: Arc<BodyWithSourceMap<'db>>,
    /// The sites of that body.
    pub sites: Arc<BodySites<'db>>,
}

/// The `TypeId` of the anonymous class at `anon_index` in the body of
/// `func`, the one identity every producer of a `DeclOrigin::Anonymous` id
/// shares.
pub fn anonymous_class_type_id<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    anon_index: u32,
) -> TypeId<'db> {
    let item_loc = func.item_loc(db);
    TypeId::new(
        db,
        DeclOrigin::Anonymous {
            file: func.file(db),
            top_level: item_loc.map(|loc| loc.top_level),
            nesting: item_loc.map(|loc| loc.nesting.clone()).unwrap_or_default(),
            owner: func.owner(db),
            inner: func.inner(db).into(),
            anon_index,
        },
        vlie_salsa::FqName::empty(),
    )
}

/// `node` and its ancestors that lie in the body at `body_base`, innermost
/// first. A search outward for a range a body's site records ends here:
/// what starts before the body belongs to an outer one, and a site never
/// holds it.
pub fn ancestors_in_body(
    node: &SyntaxNode,
    body_base: TextSize,
) -> impl Iterator<Item = SyntaxNode> {
    node.ancestors()
        .take_while(move |ancestor| ancestor.text_range().start() >= body_base)
}

/// Finds the lambda expression beneath any HIR annotation wrappers.
/// Returns `None` for a non-lambda, a dangling index, or an annotation cycle.
pub fn unwrap_annotated_lambda<'db>(body: &Body<'db>, expr: ExprId<'db>) -> Option<ExprId<'db>> {
    let expr = body.unannotated(expr)?;
    matches!(body.exprs[expr], Expr::Lambda { .. }).then_some(expr)
}
