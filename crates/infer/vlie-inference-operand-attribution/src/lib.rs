// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Numeric, conditional, assignment annotation, and switch case operand attribution.

/// Matches binary assignment annotations against their class view.
pub mod binary_assignment_annotations;
/// Attributes numeric, condition and index operand types and checks their conversions.
pub mod numeric_and_condition_attribution;
/// Determines operator token ranges, operand positions and conventional signatures.
pub mod operator_argument_shapes;
/// Checks a Java switch case label during attribution.
pub mod switch_check_case_label;
