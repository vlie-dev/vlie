// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Black-box LSP benchmark and multi-server comparison scenarios driven
//! exclusively over stdio through `vlie-bench-harness`.

#[cfg(test)]
use vlie_test_support as _;

pub mod lsp;
pub mod servers;
