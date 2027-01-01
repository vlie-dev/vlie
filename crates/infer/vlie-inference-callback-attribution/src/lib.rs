// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lambda and method-reference target attribution, callback compatibility, implicit parameters, and functional throws clauses.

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
