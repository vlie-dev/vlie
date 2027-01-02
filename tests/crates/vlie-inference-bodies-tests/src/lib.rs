// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for body inference and its tracked queries.

#[cfg(test)]
use vlie_test_support as _;

#[cfg(test)]
mod changed_signature;
#[cfg(test)]
mod detached;
#[cfg(test)]
mod expressions;
#[cfg(test)]
mod former_entry;
#[cfg(test)]
mod former_query_cycles;
#[cfg(test)]
mod query;

#[cfg(test)]
mod former_body_inference;

#[cfg(test)]
mod former_diagnostic_queries;

#[cfg(test)]
mod review_facades;
#[cfg(test)]
mod walk_contract;

#[cfg(test)]
mod delegation_and_builder;
