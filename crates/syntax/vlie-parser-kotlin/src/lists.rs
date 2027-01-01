// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The end of a comma-separated list in brackets, and the recovery from what
//! doesn't belong to the list.

use vlie_syntax::parser::core::Parser;
use crate::declarations::AfterElement;
use vlie_diagnostics::DiagnosticKind;
use vlie_syntax_kind::SyntaxKind;

/// The token that closes a list, and the error for a list that lacks it.
pub(super) struct ListEnd {
    pub(super) token: SyntaxKind,
    pub(super) missing: DiagnosticKind,
}

/// The end of a type argument or type parameter list.
pub(super) const TYPE_LIST: ListEnd = ListEnd {
    token: SyntaxKind::GT,
    missing: DiagnosticKind::KExpectedGt,
};

/// The end of a function type parameter list.
pub(super) const FUNCTION_TYPE_PARAM_END: ListEnd = ListEnd {
    token: SyntaxKind::R_PAREN,
    missing: DiagnosticKind::KExpectedRParen,
};

impl ListEnd {
    /// After an entry: when neither `,` nor the closing token follows, reports
    /// the closing token as missing, unless the entry has an error there. The
    /// report comes first, because a skip that stops at its token budget
    /// silences what follows it. A recognizable next entry is kept if the
    /// preceding entry consumed input. Returns what follows the entry.
    pub(super) fn after_entry(
        &self,
        p: &mut Parser,
        entry_start: usize,
        at_end: impl Fn(&Parser) -> bool,
        at_element: impl Fn(&Parser) -> bool,
    ) -> AfterElement {
        if p.eat(SyntaxKind::COMMA) {
            return AfterElement::Comma;
        }
        if p.at(self.token) {
            return AfterElement::End;
        }
        p.missing_token_diagnostic(self.missing);
        if p.current_pos() > entry_start && !at_end(p) && at_element(p) {
            return AfterElement::Element;
        }
        self.skip_fault(p, at_end)
    }

    /// Skip a reported fault in bounded `ERROR` nodes, up to a separator,
    /// the closer or a boundary of the enclosing construct.
    pub(super) fn skip_fault(
        &self,
        p: &mut Parser,
        at_end: impl Fn(&Parser) -> bool,
    ) -> AfterElement {
        p.skip_fault(|p| p.at(SyntaxKind::COMMA) || p.at(self.token) || at_end(p));
        if p.eat(SyntaxKind::COMMA) {
            AfterElement::Comma
        } else {
            AfterElement::End
        }
    }

    /// Whether a list goes on after an entry. A comma before the closer is
    /// a trailing one.
    pub(super) fn goes_on(
        &self,
        p: &mut Parser,
        entry_start: usize,
        at_end: impl Fn(&Parser) -> bool,
        at_element: impl Fn(&Parser) -> bool,
    ) -> bool {
        match self.after_entry(p, entry_start, at_end, at_element) {
            AfterElement::Comma => !p.at(self.token),
            AfterElement::Element => true,
            AfterElement::End => false,
        }
    }

    /// Closes the list. If the closer is missing, `after_entry` has already
    /// reported the fault.
    pub(super) fn close(&self, p: &mut Parser) {
        p.eat(self.token);
    }
}
