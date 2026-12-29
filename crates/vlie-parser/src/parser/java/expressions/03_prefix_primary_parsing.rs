// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Prefix / Primary Helpers ===

/// Advance `i` past zero or more type annotations (`@Name`, `@a.b.Name(...)`)
/// before an array dimension `[]`.
fn skip_type_annotations(p: &Parser, mut i: usize) -> usize {
    while p.nth(i) == SyntaxKind::AT && p.nth(i + 1) == SyntaxKind::IDENT {
        i += 2;
        while p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::IDENT {
            i += 2;
        }
        if p.nth(i) == SyntaxKind::L_PAREN {
            let mut depth = 0usize;
            loop {
                match p.nth(i) {
                    SyntaxKind::EOF => return i,
                    SyntaxKind::L_PAREN => depth += 1,
                    SyntaxKind::R_PAREN => {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
        }
    }
    i
}

/// Return whether a primitive/`void` keyword at the cursor begins a type
/// operand: a class literal's or an array constructor reference's.
pub(crate) fn primitive_starts_type_operand(p: &Parser) -> bool {
    let mut i = 1; // skip the primitive keyword itself
    let mut dims = 0usize;
    loop {
        let after_annos = skip_type_annotations(p, i);
        if p.nth(after_annos) == SyntaxKind::L_BRACKET
            && p.nth(after_annos + 1) == SyntaxKind::R_BRACKET
        {
            i = after_annos + 2;
            dims += 1;
        } else {
            break;
        }
    }
    (p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::CLASS_KW)
        || (dims > 0 && p.nth(i) == SyntaxKind::COLON_COLON)
}

/// Offset of the first token after an optionally qualified name.
pub(crate) fn after_qualified_name(p: &Parser) -> usize {
    let mut offset = 1;
    while p.nth(offset) == SyntaxKind::DOT && p.nth(offset + 1) == SyntaxKind::IDENT {
        offset += 2;
    }
    offset
}

/// Whether a name ends in array dimensions and then a class literal or
/// method reference delimiter. Empty brackets distinguish a type from indexing.
pub(crate) fn starts_array_type_operand(p: &Parser, mut i: usize) -> bool {
    let mut dims = 0usize;
    loop {
        let after_annos = skip_type_annotations(p, i);
        if p.nth(after_annos) == SyntaxKind::L_BRACKET
            && p.nth(after_annos + 1) == SyntaxKind::R_BRACKET
        {
            i = after_annos + 2;
            dims += 1;
        } else {
            break;
        }
    }
    if dims == 0 {
        return false;
    }
    (p.nth(i) == SyntaxKind::DOT && p.nth(i + 1) == SyntaxKind::CLASS_KW)
        || p.nth(i) == SyntaxKind::COLON_COLON
}
