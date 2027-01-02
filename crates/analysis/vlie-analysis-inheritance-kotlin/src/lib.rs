// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin construction, inheritance cycles, expansive inheritance,
//! overrides, and class-kind diagnostics.
//! Declaration-level checks live in `semantic`, while `hir` reads
//! resolved constructor argument and super-call facts.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | A supertype edit in another file opens and closes an inheritance cycle | incremental recomputation | REQ-6201 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/inheritance_cycles.rs::a_supertype_edit_in_another_file_opens_and_closes_the_cycle` |
//! | A supertype edit in another file changes what a class must implement | incremental recomputation | REQ-6205 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/inherited_members.rs::a_kotlin_supertype_edit_is_seen_through_the_table` |
//! | An edit of a supertype that changes no member reads the override table from its memo | incremental recomputation | REQ-6205 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/inherited_members.rs::a_supertype_edit_that_changes_no_member_reads_the_table_from_its_memo` |
//! | A `super` call follows an edit of the defaults its supertype declares | incremental recomputation | REQ-6212 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/super_calls.rs::the_call_follows_an_edit_of_the_supertype` |
//! | A super call with many different overload arities uses the selected declaration's actual argument mapping | pure data structure or algorithm | REQ-6212 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/super_calls.rs::each_overload_is_read_once` |
//! | An exact applicable overload supplies its own defaults, while an unrelated same-arity overload cannot hide omitted arguments | pure data structure or algorithm | REQ-6212 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/super_calls.rs::an_exact_overload_ends_the_search_before_any_default_is_asked_for` |
//! | A generated data class member reads its own override edges once, not every inherited member | pure data structure or algorithm | REQ-6283 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/data_class_members.rs::a_generated_member_reads_its_own_edges_once` |
//! | A generated data class member keeps only the edges that no written member has | pure data structure or algorithm | REQ-6283 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/data_class_members.rs::a_generated_member_keeps_only_edges_no_written_one_has` |
//! | The walk over `this(...)` calls follows a long chain of constructors to its end | pure data structure or algorithm | REQ-6752 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/constructor_delegation.rs::a_long_chain_of_constructors_is_followed_to_its_end` |
//! | The walk over value class parameters follows a long chain to its end | pure data structure or algorithm | REQ-6275 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/value_class_recursion.rs::a_long_chain_is_followed_to_its_end` |
//! | The expansive inheritance walk reads a deeply nested type argument without recursion | pure data structure or algorithm | REQ-6017 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/expansive_inheritance.rs::a_deeply_nested_argument_is_read_without_recursion` |
//! | A name bound in constructor arguments hides an instance member only within its scope | pure data structure or algorithm | REQ-6755 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/instance_access.rs::a_binding_ends_with_its_scope` |
//! | An edit of the file that declares a supertype changes each verdict that reads it | incremental recomputation | REQ-6202 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/edits_and_versions.rs::the_rules_of_a_supertype_list_follow_the_declared_class` |
//! | An edit of a body or a comment leaves the override table of every check that reads it | incremental recomputation | REQ-6283 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/edits_and_versions.rs::an_edit_of_a_body_or_a_comment_leaves_the_override_table` |
//! | A library on the class path answers and stops answering for a supertype | incremental recomputation | REQ-6202 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/library_supertypes.rs::a_change_of_the_class_path_changes_the_answer` |
//! | Every class on an inheritance cycle is reported by its name | pure data structure or algorithm | REQ-6201 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/inheritance_cycles.rs::every_class_of_a_cycle_is_reported_at_its_name` |
//! | The supertypes of a class include at most one open class | pure data structure or algorithm | REQ-6202 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/supertype_list.rs::a_class_extends_one_open_class_and_any_interfaces` |
//! | A nullable supertype also breaks the rules of the class it names | pure data structure or algorithm | REQ-6202 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/supertype_list.rs::a_nullable_supertype_breaks_the_rules_of_its_class_too` |
//! | Delegation accepts an interface instead of a class | pure data structure or algorithm | — | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/interface_delegation.rs::a_class_cannot_be_delegated` |
//! | An inheritor of a sealed type must be in its package | pure data structure or algorithm | REQ-6278 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/sealed_supertypes.rs::an_inheritor_is_declared_in_the_package_of_the_sealed_type` |
//! | A local class or object cannot extend a sealed type | pure data structure or algorithm | REQ-6279 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/sealed_supertypes.rs::a_local_class_or_object_cannot_extend_a_sealed_type` |
//! | A function interface has precisely one abstract method after inheritance | pure data structure or algorithm | REQ-6257 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/fun_interface_members.rs::exactly_one_abstract_method_is_left_after_inheritance` |
//! | A concrete class implements the abstract members it inherits | pure data structure or algorithm | REQ-6205 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/inherited_members.rs::a_concrete_class_implements_what_it_inherits` |
//! | An implementation shared by different interfaces conflicts | pure data structure or algorithm | REQ-6206 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/inherited_conflicts.rs::two_interfaces_with_an_implementation_between_them_conflict` |
//! | An override requires a member with the same signature | pure data structure or algorithm | REQ-6203 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_rules.rs::an_override_needs_a_member_of_its_signature` |
//! | A receiver forms part of the overridden signature | pure data structure or algorithm | REQ-6203 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_signatures.rs::the_receiver_is_part_of_the_signature` |
//! | A final member cannot be overridden | pure data structure or algorithm | REQ-6204 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_rules.rs::a_final_member_is_not_overridden` |
//! | An overriding function result narrows or stays the same | pure data structure or algorithm | REQ-6207 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_rules.rs::a_return_type_narrows_or_stays` |
//! | An overriding property result narrows unless both properties are mutable | pure data structure or algorithm | REQ-6208 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_rules.rs::a_property_type_narrows_unless_both_are_var` |
//! | An immutable property cannot override a mutable one | pure data structure or algorithm | REQ-6209 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_rules.rs::a_val_does_not_override_a_var` |
//! | A suspend modifier must agree between overrides | pure data structure or algorithm | REQ-6210 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_rules.rs::suspend_is_part_of_the_contract` |
//! | An overriding member cannot declare a default argument | pure data structure or algorithm | REQ-6211 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/override_defaults.rs::each_parameter_with_a_default_is_reported_as_a_whole` |
//! | A call with more arguments than any candidate's parameter list has no omitted-default finding | pure data structure or algorithm | REQ-6212 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/super_calls.rs::a_count_outside_the_parameter_list_cannot_wrap_to_a_match` |
//! | A secondary constructor delegates to the primary constructor when one exists | pure data structure or algorithm | REQ-6212 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/constructor_delegation_to_primary.rs::a_secondary_constructor_calls_the_primary_one` |
//! | A constructor leading into a cycle is diagnosed too | pure data structure or algorithm | REQ-6752 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/constructor_delegation.rs::a_call_on_the_way_into_a_cycle_is_reported_too` |
//! | Only a lambda with one parameter binds implicit `it` | pure data structure or algorithm | REQ-6755 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/instance_access.rs::only_a_lambda_with_one_parameter_binds_implicit_it` |
//! | Class identity belongs to the constructor being initialized, including its argument's nested anonymous bodies | pure data structure or algorithm | REQ-6755 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/instance_access.rs::the_local_class_identity_is_independent_of_its_nested_object_body` |
//! | A self reference wrapping a type parameter makes its inheritance expansive | pure data structure or algorithm | REQ-6017 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/expansive_inheritance.rs::a_self_reference_that_wraps_the_parameter_grows` |
//! | A value class that leads into recursive containment is diagnosed | pure data structure or algorithm | REQ-6275 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/value_class_recursion.rs::a_class_that_leads_into_a_cycle_is_recursive_too` |
//! | An inherited final component conflicts once regardless of unrelated properties | pure data structure or algorithm | REQ-6283 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/data_class_members.rs::extra_properties_do_not_duplicate_a_component_conflict` |
//! | A generated copy over an inherited signature would gain forbidden defaults | pure data structure or algorithm | REQ-6284 | `tests/crates/vlie-analysis-inheritance-kotlin-tests/tests/it/data_class_members.rs::an_overridable_copy_would_gain_default_values` |

pub mod hir;
pub mod semantic;
