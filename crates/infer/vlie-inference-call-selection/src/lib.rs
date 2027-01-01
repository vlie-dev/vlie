// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Call applicability and overload selection, retained argument facts, smartcast selection, diagnostics, and delegate operator selection.

/// Combines attributed branch types and completes their open type arguments.
pub mod branch_type_facts;
/// Computes the common inferred type of two attributed branch values.
pub mod branch_type_join;
/// Selects Kotlin delegate and conventional operator members.
pub mod delegate_operator_selection;
/// Checks the required Kotlin operator modifier on invoke declarations.
pub mod invoke_modifier_checks;
/// Checks Java SAM-constructor types in Kotlin calls.
pub mod java_nullability_sam;
/// Checks argument applicability for a Kotlin call candidate.
pub mod kotlin_call_applicability;
/// Diagnoses Kotlin argument mapping and call applicability errors.
pub mod kotlin_call_diagnostics;
/// Ranks applicable Kotlin call candidates.
pub mod kotlin_call_selection;
/// Reads retained partially completed call and branch facts.
pub mod postponed_argument_facts;
/// The uses that decide a Kotlin smart cast that isn't stable (SPC-1680).
pub mod unstable_smartcast;
