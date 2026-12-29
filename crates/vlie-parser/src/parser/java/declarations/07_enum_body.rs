// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) use super::*;

// === Enum Body Helpers ===

pub(crate) fn estimate_enum_entry_pub(
    p: &Parser,
    enum_name: Option<&str>,
    after_semicolon: bool,
) -> bool {
    match estimate_entry(p, enum_name) {
        EnumEntry::Constant => true,
        EnumEntry::Member => false,
        EnumEntry::Unknown => !after_semicolon,
    }
}

/// How an enum body entry reads from its first tokens.
enum EnumEntry {
    Constant,
    Member,
    /// A constant before the constants' `;`, a member after it.
    Unknown,
}

fn estimate_entry(p: &Parser, enum_name: Option<&str>) -> EnumEntry {
    if p.at(SyntaxKind::IDENT) {
        let record = p.current_text() == "record" && p.nth(1) == SyntaxKind::IDENT;
        if record {
            return EnumEntry::Member;
        }
        if Some(p.current_text()) != enum_name
            && matches!(
                p.nth(1),
                SyntaxKind::L_PAREN
                    | SyntaxKind::L_BRACE
                    | SyntaxKind::COMMA
                    | SyntaxKind::SEMICOLON
            )
        {
            return EnumEntry::Constant;
        }
        return EnumEntry::Unknown;
    }
    match p.current() {
        SyntaxKind::AT | SyntaxKind::LT => EnumEntry::Unknown,
        _ => EnumEntry::Member,
    }
}
