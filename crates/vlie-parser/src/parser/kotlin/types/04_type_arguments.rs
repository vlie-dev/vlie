// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Type Arguments ===

/// Parse a type argument list: `<in T, out U, *>`
pub(crate) fn parse_type_arg_list(p: &mut Parser) -> CompletedMarker {
    crate::parser::kotlin::driver::run_parse_type_arg_list(p)
}

/// Whether the token at `offset` of a type argument or type parameter is a
/// modifier. `out` and `reified` are names too, and what ends a name can't
/// follow a modifier: `List<out>` names a class.
pub(crate) fn is_modifier_before_type_name(p: &Parser, offset: usize, soft: &[&str]) -> bool {
    let keyword = match p.nth(offset) {
        SyntaxKind::KT_IN_KW => true,
        SyntaxKind::IDENT => soft.contains(&p.nth_text(offset)),
        _ => false,
    };
    keyword
        && !matches!(
            p.nth(offset + 1),
            SyntaxKind::COMMA | SyntaxKind::COLON | SyntaxKind::GT | SyntaxKind::EOF
        )
}
