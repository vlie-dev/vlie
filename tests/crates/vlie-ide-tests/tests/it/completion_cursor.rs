// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language::{self, Java, Kotlin};
use vlie_salsa::AvailabilityLevel::{FullSemantic, FullyParsed};
use vlie_test_mocks::TestDb;

use super::completion_public::labels;
use vlie_ide_completion::completion::{Completions, completion};

/// What is offered at the `|` of `text`, before inference and with it.
fn offered(language: Language, text: &str) -> [Completions; 2] {
    let at = u32::try_from(text.find('|').unwrap()).unwrap();
    let text = text.replacen('|', "", 1);
    [FullyParsed, FullSemantic].map(|level| {
        let mut db = TestDb::at_availability(level);
        let file = db.add_file_lang(&text, language).0;
        db.seal_workspace();
        completion(db.db(), file, at.into())
    })
}

/// REQ-9314: a comment holds the cursor at its end until the delimiter that
/// closes it, and Kotlin closes a comment only with those inside it.
#[test]
fn a_comment_holds_the_cursor_until_it_is_closed() {
    for (language, comment, open) in [
        (Kotlin, "/* outer /* inner */", true),
        (Kotlin, "/* outer /* inner */ */", false),
        (Kotlin, "/** outer /* inner */", true),
        (Kotlin, "/** outer /* inner */ */", false),
        (Kotlin, "/* outer /** inner */", true),
        (Kotlin, "/* a /* b */ /* c */", true),
        (Kotlin, "/* a /* b */ /* c */ */", false),
        (Kotlin, "/* a", true),
        (Kotlin, "/**/", false),
        (Kotlin, "/***/", false),
        (Kotlin, "/*/", true),
        (Kotlin, "/*/**/", true),
        (Java, "/* outer /* inner */", false),
        (Java, "/** outer /* inner */", false),
        (Java, "/* a", true),
        (Java, "/** a", true),
        (Java, "/**/", false),
        (Java, "/*/", true),
        (Java, "/* a *\\u002f", false),
    ] {
        // An open comment runs to the end of the file.
        let rest = if open { "" } else { "\n }\n}" };
        let text = match language {
            Java => format!("class A {{ int count; void f() {{ {comment}|{rest}"),
            _ => format!("class A {{ val count = 1\n fun f() {{ {comment}|{rest}"),
        };
        let [early, full] = offered(language, &text);
        let (early, full) = (labels(&early), labels(&full));
        assert_eq!(early.is_empty(), open, "{text}: {early:?}");
        assert_eq!(full.is_empty(), open, "{text}: {full:?}");
        assert_eq!(full.contains(&"count"), !open, "{text}: {full:?}");
    }
}

/// REQ-9314: the text between two parts of a Kotlin string is text, and an
/// expression in it is code.
#[test]
fn a_template_in_a_string_is_code_and_what_follows_it_is_not() {
    for (string, names) in [
        ("\"a ${|} b\"", true),
        ("\"a ${count}| b\"", false),
        ("\"a ${count}|\"", false),
        ("\"a ${count}|${count}\"", false),
        ("\"a $cou| b\"", true),
    ] {
        let text = format!("class A {{ val count = 1\n fun f() = {string} }}");
        let [_, found] = offered(Kotlin, &text);
        assert_eq!(
            labels(&found).contains(&"count"),
            names,
            "{text}: {:?}",
            labels(&found)
        );
    }
}
