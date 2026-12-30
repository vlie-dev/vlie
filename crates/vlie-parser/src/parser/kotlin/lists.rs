// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The end of a comma-separated list in brackets, and the recovery from what
//! doesn't belong to the list.

use crate::parser::core::Parser;
use crate::parser::diagnostic::DiagnosticKind;
use vlie_common::SyntaxKind;

/// The token that closes a list, and the error for a list that lacks it.
pub(super) struct ListEnd {
    pub(super) token: SyntaxKind,
    pub(super) missing: DiagnosticKind,
}

impl ListEnd {
    /// After an entry: when neither `,` nor the closing token follows, reports
    /// the closing token as missing, unless the entry has an error there, and
    /// lets `skip` pass what doesn't belong to the list. The report comes
    /// first, because a skip that stops at its token budget silences what
    /// follows it. Returns whether the list is faulty.
    pub(super) fn recover(&self, p: &mut Parser, skip: fn(&mut Parser)) -> bool {
        let faulty = !p.at(SyntaxKind::COMMA) && !p.at(self.token);
        if faulty {
            p.missing_token_diagnostic(self.missing);
            skip(p);
        }
        faulty
    }

    /// Closes the list. A closing token missing from a `faulty` one has its
    /// error already.
    pub(super) fn close(&self, p: &mut Parser, faulty: bool) {
        if !p.eat(self.token) && !faulty {
            p.missing_token_diagnostic(self.missing);
        }
    }
}
