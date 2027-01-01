// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Language server protocol, session, diagnostics, and shared editor
//! test fixtures.

#[cfg(test)]
use vlie_test_support as _;

pub mod scheduling;
pub mod state;
pub mod wire;

use vlie_lsp_protocol::diagnostics::FileReport;

/// Build a report with `n` empty diagnostics for protocol tests.
pub fn report(n: usize) -> FileReport {
    let items = vec![gen_lsp_types::Diagnostic::default(); n];
    let result_id = vlie_lsp_protocol::diagnostics::result_id(&items);
    FileReport {
        items,
        sources: Vec::new(),
        partial: false,
        result_id,
    }
}

