// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lambda and method-reference target attribution, callback compatibility, implicit parameters, and functional throws clauses.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Callable target decomposition classifies Kotlin function types, `FunctionN`/`SuspendFunctionN`, `KFunctionN`/`KSuspendFunctionN`, `KProperty*`/`KMutableProperty*`, base reflection interfaces, SAM interfaces, and `Expected::CallbackInputs`. | pure data structure or algorithm | REQ-2301 | `tests/it/callable_ref_target.rs::current_expected_callable_all_expected_variants_and_stack` |
//! | Deferred Kotlin lambdas targeting non-`fun` Kotlin interfaces emit `K08001` with unknown parameter placeholders while leaving the deferred inference variable unbound. | pure data structure or algorithm | REQ-2261 | `tests/it/deferred_lambda_compatibility.rs::non_fun_kotlin_interface_reports_mismatch_and_leaves_var_unbound` |
//! | Functional interface throws extraction substitutes generic exception parameters, intersects merged override-equivalent throws clauses, and returns `None` for non-functional types. | pure data structure or algorithm | REQ-2437 | `tests/it/function_throws.rs::merged_override_equivalent_methods_intersect_throws_and_reject_incompatible_returns` |
//! | Implicit `it` target detection and scope entry classify non-functional targets across primitives, arrays, flexible, intersection, bounded type-parameter, and open inference-variable types while preserving nested lambda inheritance and PCLA rollback. | pure data structure or algorithm | REQ-2260 | `tests/it/implicit_parameter_entry.rs::bind_lambda_implicit_scope_nested_lambdas_inherit_or_shadow_outer_it` |
//! | Callback classification, owner naming, potential applicability (including Kotlin source element-typed varargs), and candidate disagreement projection separate functional and non-functional argument positions. | pure data structure or algorithm | REQ-2436 | `tests/it/method_reference_attribution/applicability_and_callbacks.rs::potentially_applicable_checks_kotlin_source_element_typed_vararg_for_callbacks` |
//! | Method reference combination delegates Kotlin references through `ExprWalk`, types array/generic/default constructors and bound/unbound/static/facade references against solved, unsolved, or absent SAM targets, and emits `J08010` on inapplicable arities. | pure data structure or algorithm | REQ-2310, REQ-2311, REQ-2312 | `tests/it/method_reference_attribution/infer_method_ref_advanced.rs::infer_method_ref_combine_emits_j08010_only_when_no_declarable_arity_and_guards_hold` |

/// Expected callable target decomposition for Kotlin callable references.
pub mod callable_ref_target;
/// Checks whether a deferred lambda is compatible with a candidate's expected functional target.
pub mod deferred_lambda_compatibility;
/// Determines functional interface exceptions.
pub mod function_throws;
/// Binds implicit callback parameters as attribution enters their lambda.
pub mod implicit_parameter_entry;
/// Method reference attribution.
pub mod method_reference_attribution;
