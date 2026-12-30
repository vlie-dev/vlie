// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

/// Parse a type declaration (class, interface, enum, record, annotation type).
pub(crate) fn parse_type_declaration(p: &mut Parser) {
    crate::parser::java::driver::run_type_declaration(p);
}

/// Whether a nonempty sequence of annotations takes the remaining input.
pub(crate) fn only_annotations_remain(p: &Parser) -> bool {
    super::lookahead::annotations_end(p, 0)
        .is_some_and(|end| end != 0 && p.nth(end) == SyntaxKind::EOF)
}
