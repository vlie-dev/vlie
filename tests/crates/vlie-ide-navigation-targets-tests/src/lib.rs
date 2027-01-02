// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public IDE navigation targets unit tests.

#[cfg(test)]
use vlie_test_support as _;

#[cfg(test)]
mod target;

#[cfg(test)]
mod document_link_address_boundaries;

#[cfg(test)]
mod contracts;

#[cfg(test)]
mod hierarchy_calls;

#[cfg(test)]
mod type_definition;

#[cfg(test)]
mod edge_cases;

#[cfg(test)]
mod body_hierarchy;

#[cfg(test)]
mod binary_replacement;

#[cfg(test)]
mod library_fixture;

#[cfg(test)]
mod additional_boundaries;
