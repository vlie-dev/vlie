// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated unit tests of inference diagnostic passes.
//!
//! Tests of the individual post-attribution decisions, with pre-resolved
//! input facts supplied by the test and in-memory declarations.

#[cfg(test)]
use vlie_test_support as _;

#[cfg(test)]
mod checked;
#[cfg(test)]
mod expressions;
#[cfg(test)]
mod kotlin;
#[cfg(test)]
mod lint_cases;
#[cfg(test)]
mod members;
#[cfg(test)]
mod support;
#[cfg(test)]
mod switch_cases;
