// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Invocation applicability and argument diagnostics, constructor selection, and receiver nullability checks.

/// Checks Java assignments and nullable receiver, callable reference and operator usage.
pub mod assignment_and_nullability_checks;
/// Checks Java functional argument congruence and resolves method-reference qualifiers.
pub mod functional_argument_checks;
/// Checks invocation arguments, explicit type arguments and candidate accessibility.
pub mod invocation_checks;
/// Checks polymorphic Java arguments against the selected invocation.
pub mod java_polymorphic_argument_checks;
/// Finds the operator token range to highlight in the body diagnostic.
pub mod operator_diagnostic_range;
/// Resolves constructors and selects invocation candidates through receiver types.
pub mod receiver_and_constructor_selection;
