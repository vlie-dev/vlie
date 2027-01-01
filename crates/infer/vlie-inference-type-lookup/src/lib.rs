// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type lookup in a body scope, enclosing classes and local property declarations.

/// Completes a Kotlin type test or cast that omits its class type arguments.
pub mod bare_type;
/// Resolves types and classifier values in the current body and its enclosing scopes.
pub mod body_scope_type_lookup;
/// Tracks implicit lambda parameters and the targets that inform their types.
pub mod implicit_parameter_context;
/// Obtains a property type from its written declaration, signature or initializer.
pub mod property_type_inference;
