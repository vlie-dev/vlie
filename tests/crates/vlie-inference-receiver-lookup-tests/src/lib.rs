// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for receiver, candidate and operand lookup.

#[cfg(test)]
use vlie_test_support as _;

#[cfg(test)]
mod assignment_plugin_configuration;
#[cfg(test)]
mod bare_call_scope;
#[cfg(test)]
mod call_site;
#[cfg(test)]
mod callable_type;
#[cfg(test)]
mod callback_signatures;
#[cfg(test)]
mod candidate_signatures;
#[cfg(test)]
mod checked_callback_thrown;
#[cfg(test)]
mod convention_receiver_context;
#[cfg(test)]
mod delegate_operator_contracts;
#[cfg(test)]
mod extension_declarations;
#[cfg(test)]
mod fixture;
#[cfg(test)]
mod implicit_parameter_types;
#[cfg(test)]
mod intrinsic_operator_shapes;
#[cfg(test)]
mod java_accessor_shapes;
#[cfg(test)]
mod java_invocation_parts;
#[cfg(test)]
mod kotlin_member_signatures;
#[cfg(test)]
mod lexical_receiver_tower;
#[cfg(test)]
mod lint_denotes_type;
#[cfg(test)]
mod nullable_inference;
#[cfg(test)]
mod operand_types;
#[cfg(test)]
mod operator_candidate_shapes;
#[cfg(test)]
mod overload_inputs;
#[cfg(test)]
mod property_declarations;
#[cfg(test)]
mod receiver_bounds;
#[cfg(test)]
mod receiver_scope;
#[cfg(test)]
mod visible_type_closure;

#[cfg(test)]
inventory::submit! { vlie_test_mocks::body_inference::PROVIDER }
