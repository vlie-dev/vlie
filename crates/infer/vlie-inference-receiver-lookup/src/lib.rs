// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Receiver and member scope lookup, candidate signatures, callable and
//! operand types, and lookup constraints.

/// Checks whether the assignment plugin is configured for a written target.
pub mod assignment_plugin_configuration;
/// Locates declaration and property scopes for an unqualified call.
pub mod bare_call_scope;
/// Describes call sites, creation constructors and diamond inference inputs.
pub mod call_site;
/// Unwraps a callable receiver to the function type it exposes.
pub mod callable_type;
/// Describes callback inputs and expected function signatures for candidate mapping.
pub mod callback_signatures;
/// Determines candidate parameters and owner arguments as seen by the caller.
pub mod candidate_signatures;
/// Obtains checked exceptions thrown by a Java callback argument.
pub mod checked_callback_thrown;
/// Determines the body context for conventional receiver and member lookup.
pub mod convention_receiver_context;
/// Describes constraints and lookup results of Kotlin delegate operators.
pub mod delegate_operator_contracts;
/// Finds the declaration and receiver type of an extension member.
pub mod extension_declarations;
/// Represents the priority level of an extension property candidate.
pub mod extension_property_level;
/// Obtains the known type and target of an implicit lambda parameter.
pub mod implicit_parameter_types;
/// Recognizes intrinsic operator forms from the attributed operand shapes.
pub mod intrinsic_operator_shapes;
/// Recognizes Java getter and setter shapes exposed as Kotlin properties.
pub mod java_accessor_shapes;
/// Describes the nested and inferred portions of a Java invocation.
pub mod java_invocation_parts;
/// Obtains Kotlin member parameter signatures from source and classpath declarations.
pub mod kotlin_member_signatures;
/// Lexical receiver tower.
pub mod lexical_receiver_tower;
/// Checks optional javac warnings that distinguish values from type names.
pub mod lint_denotes_type;
/// Determines when Kotlin infers a variable or its definitely-not-null form.
pub mod nullable_inference;
/// Determines operand primitive types, conversion and nullability.
pub mod operand_types;
/// Describes operator candidates and failed convention lookups.
pub mod operator_candidate_shapes;
/// Collects argument shapes and visibility verdicts for overload applicability.
pub mod overload_inputs;
/// Finds a property declaration, accessor and omitted type source.
pub mod property_declarations;
/// Checks receiver upper bounds for Kotlin member selection and extension applicability.
pub mod receiver_bounds;
/// Finds the enclosing, lexical and qualified receivers available at an expression.
pub mod receiver_scope;
/// Checks whether a type and the members reachable from it are visible to the consumer.
pub mod visible_type_closure;
