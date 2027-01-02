// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java statement normal-completion graph traversal.

//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A dead statement reports the first unreachable statement and recovery resumes. | pure data structure or algorithm | — | `tests/it/reader.rs::dead_statement_sequence_reports_first_unreachable_and_recovery_resumes` |
//! | Ordinary if conditions are not folded for reachability. | pure data structure or algorithm | — | `tests/it/reader.rs::ordinary_if_does_not_consult_constant_even_if_both_branches_are_abrupt` |
//! | Loop tests govern completion, with only reachable breaks exiting. | pure data structure or algorithm | — | `tests/it/reader.rs::loop_condition_controls_completion_and_only_reachable_break_exits` |
//! | A break targets the owning loop rather than an enclosing loop. | pure data structure or algorithm | — | `tests/it/reader.rs::unconditional_loop_break_is_owned_by_the_enclosing_loop` |
//! | An abrupt finally discards the protected break. | pure data structure or algorithm | — | `tests/it/reader.rs::abrupt_finally_discards_protected_break_but_normal_finally_preserves_it` |
//! | Catch clauses are reachable independently of the protected region. | pure data structure or algorithm | — | `tests/it/reader.rs::catch_region_starts_alive_even_when_try_body_returns` |
//! | A legacy switch can miss its labels while an enhanced switch cannot. | pure data structure or algorithm | — | `tests/it/reader.rs::legacy_switch_can_miss_labels_but_enhanced_switch_cannot` |
//! | Only the original body reuses the query graph. | pure data structure or algorithm | — | `tests/it/reader.rs::graph_for_body_reuses_query_graph_only_for_original_body` |
//! | A continue reaches a do-while condition even after an abrupt body. | pure data structure or algorithm | — | `tests/it/reader.rs::do_while_continue_reaches_the_condition_and_constant_false_completes` |
//! | Completing colon-form groups reach the following group. | pure data structure or algorithm | — | `tests/it/reader.rs::default_switch_completing_group_falls_through_to_following_group` |
//! | A labeled break makes its owning block complete. | pure data structure or algorithm | — | `tests/it/reader.rs::labeled_block_recovers_at_its_break_target` |
//! | A switch initializer that produces a value restores liveness in recovery. | pure data structure or algorithm | — | `tests/it/reader.rs::switch_initializer_with_expression_arm_restores_alive_after_recovery` |
//! | An unreachable empty statement does not revive its successor. | pure data structure or algorithm | — | `tests/it/reader.rs::empty_unreachable_statement_does_not_revive_the_following_statement` |
//! | A dead region reports its cleanup findings without publishing jumps. | pure data structure or algorithm | — | `tests/it/reader.rs::dead_region_cleanup_judgments_do_not_revive_or_publish_breaks` |
//! | The synchronized statement completes exactly when its body completes. | pure data structure or algorithm | — | `tests/it/reader.rs::synchronized_completion_is_the_completion_of_its_body` |
//! | A null label makes a switch enhanced. | pure data structure or algorithm | — | `tests/it/reader.rs::null_label_makes_a_switch_enhanced_without_a_default` |
//! | An abrupt finally discards a pending yield from an operand arm. | pure data structure or algorithm | — | `tests/it/reader.rs::a_switch_arm_yield_can_recover_but_an_abrupt_finally_discards_it` |
//! | Malformed pattern alternatives do not panic during completion. | error path | — | `tests/it/reader.rs::malformed_switch_pattern_does_not_make_completion_panic` |
//! | A malformed literal label leaves the switch's ordinary no-match completion possible. | error path | REQ-2601 | `tests/it/reader.rs::malformed_literal_label_is_not_an_enhanced_switch_label` |
//! | Cyclic disjunctions retain their valid null alternative. | error path | — | `tests/it/reader.rs::cyclic_switch_label_still_recognizes_a_reachable_null_alternative` |
//! | A false loop condition reports the first unreachable statement and reads recovery. | pure data structure or algorithm | REQ-7555 | `tests/it/reader.rs::while_false_recovery_marks_first_statement_and_visits_its_body` |
//! | Switch expressions in value operands retain an enclosing break target. | pure data structure or algorithm | REQ-9781 | `tests/it/reader.rs::switch_expressions_in_region_operands_preserve_break_to_enclosing_label` |
//! | Empty switches and reachable breaks need no type-enhancement judgment. | pure data structure or algorithm | — | `tests/it/reader.rs::empty_switch_and_reachable_break_need_no_type_enhancement` |
//! | Dangling statements do not enter completion, and valid siblings retain their order. | error path | REQ-7555 | `tests/it/reader.rs::dangling_statements_are_not_read_and_valid_siblings_keep_order` |
//! | An active completion region cannot be entered through a malformed back edge. | error path | REQ-9889 | `tests/it/reader.rs::cyclic_loop_recovery_does_not_repeat_the_same_active_region` |
//! | A recovered non-Boolean loop test permits condition exit even with an abrupt body. | error path | REQ-7555 | `tests/it/reader.rs::non_boolean_loop_constant_preserves_possible_condition_exit` |
//! | A declaration and malformed expression statement preserve the following statement's reachability. | error path | REQ-7555 | `tests/it/reader.rs::missing_expression_statement_and_let_keep_sequence_reachable` |
//! | A recovered continue inside a switch operand reaches the enclosing do-while condition. | error path | REQ-9781 | `tests/it/reader.rs::switch_operand_continue_reaches_the_enclosing_do_while_condition` |

mod reader;
pub use reader::{CompletionReader, Liveness, RegionState, graph_for_body};
