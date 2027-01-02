// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated public contract tests for vlie-inference-member-attribution.

#[cfg(test)]
mod fixtures;
#[cfg(test)]
use vlie_test_support as _;

#[cfg(test)]
mod bare_call_receiver_scope;

#[cfg(test)]
mod candidate_receiver_result;

#[cfg(test)]
mod class_ref;

#[cfg(test)]
mod delegate_receiver_constraints;

#[cfg(test)]
mod extension_property_visibility;

#[cfg(test)]
mod function_receiver_calls;

#[cfg(test)]
mod implicit_receiver_queries;

#[cfg(test)]
mod java_accessor_candidates;

#[cfg(test)]
mod member_access_and_type_resolution;

#[cfg(test)]
mod property_cycles;
