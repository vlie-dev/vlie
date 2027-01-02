// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language::{Java, Kotlin};
use vlie_test_mocks::TestDb;

use vlie_ide_completion::completion::cursor_token::{CursorToken, cursor_token};

/// REQ-9314: a literal holds the cursor at its end until its closing quote,
/// and so does a Kotlin string after a `${}` in it.
#[test]
fn a_literal_holds_the_cursor_until_it_is_closed() {
    for (language, literal, open) in [
        (Java, "\"abc", true),
        (Java, "\"abc\"", false),
        (Java, "\"abc\\\"", true),
        (Java, "\"abc\\\\\"", false),
        (Java, "\"abc\\u0022", false),
        (Java, "\"\"", false),
        (Java, "\"\"\"\n a", true),
        (Java, "\"\"\"\n a\"\"\"", false),
        (Java, "\"\"\"\n a\\\"\"\"", true),
        (Java, "'a", true),
        (Java, "'a'", false),
        (Java, "'\\''", false),
        (Java, "'\\'", true),
        (Java, "'\\q", true),
        (Java, "''", false),
        (Kotlin, "\"abc", true),
        (Kotlin, "\"abc\"", false),
        (Kotlin, "\"${x}", true),
        (Kotlin, "\"${x}\"", false),
        (Kotlin, "\"a${x}b", true),
        (Kotlin, "\"\"\"a\n${x}", true),
        (Kotlin, "\"\"\"a\n${x}\"\"\"", false),
        (Kotlin, "'a", true),
        (Kotlin, "'a'", false),
        (Kotlin, "'ab'", false),
        (Kotlin, "'\\'", true),
    ] {
        let text = match language {
            Java => format!("class A {{ Object o = {literal}"),
            _ => format!("val o = {literal}"),
        };
        let mut db = TestDb::new();
        let file = db.add_file_lang(&text, language).0;
        db.seal_workspace();
        let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
        let lexed = vlie_parse_queries::queries::lexed(db.db(), file);
        let found = cursor_token(&root, rowan::TextSize::of(text.as_str()), &lexed);
        assert_eq!(matches!(found, CursorToken::Text), open, "{text}");
    }
}
