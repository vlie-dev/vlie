// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public contract tests for vlie-inference-flow-attribution.

#[cfg(test)]
use vlie_test_support as _;

#[cfg(test)]
mod contract_returns;
#[cfg(test)]
mod equality;
#[cfg(test)]
mod fixture;
#[cfg(test)]
mod loop_control_facts;
#[cfg(test)]
mod refinements_conditions;
#[cfg(test)]
mod refinements_facts;
#[cfg(test)]
mod smart_cast_application;
#[cfg(test)]
mod smart_cast_invalidation;
#[cfg(test)]
mod when_facts;
