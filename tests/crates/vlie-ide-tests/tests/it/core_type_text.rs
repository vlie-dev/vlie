// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ide_symbol_queries::type_text::kotlin_identifier;

#[test]
fn a_name_kotlin_cannot_write_plainly_is_in_backticks() {
    for plain in ["name", "_1", "naïve", "a٤", "value"] {
        assert_eq!(kotlin_identifier(plain), plain);
    }
    for quoted in ["1st", "٤a", "is", "two words", "a$b", "a\u{301}", ""] {
        assert_eq!(kotlin_identifier(quoted), format!("`{quoted}`"));
    }
}
