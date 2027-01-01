// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Pinned upstream source files, lexer/parser/HIR conformance, and
//! compiler verdict comparison.

#[cfg(test)]
use vlie_test_support as _;

/// Downloading, dumping, and checking the upstream source corpora.
pub mod corpus;
