// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Downloading and checking the upstream source corpora.

#![expect(
    clippy::print_stdout,
    reason = "source-corpus commands write their reports to stdout"
)]
#![expect(
    clippy::print_stderr,
    reason = "source-corpus commands write progress and warnings to stderr"
)]

#[cfg(test)]
use vlie_test_support as _;

/// Downloading, dumping, and checking the upstream source corpora.
pub mod corpus;
