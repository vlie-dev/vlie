// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which import a comment on an import's line belongs to, however many lines
//! the comment covers.

use Language::{Java, Kotlin};
use rowan::TextRange;
use vlie_core::Language;
use vlie_ide_source_generation::formatting::ImportLayout;
use vlie_ide_source_generation::imports::ImportBlock;

fn applied(text: &str, edit: Option<(TextRange, String)>) -> String {
    let Some((range, insert)) = edit else {
        return text.to_owned();
    };
    let mut out = text.to_owned();
    out.replace_range(std::ops::Range::<usize>::from(range), &insert);
    out
}

/// Checks each text and path to add against the text with the import added,
/// also with CRLF line endings.
fn assert_added(cases: &[(Language, &str, &str, &str)]) {
    for &(language, text, path, expected) in cases {
        // A text of one line has no line ending to follow.
        for crlf in [false, text.contains('\n')] {
            let [text, expected] = [text, expected].map(|text| {
                if crlf {
                    text.replace('\n', "\r\n")
                } else {
                    text.to_owned()
                }
            });
            let block = ImportBlock::from_text("A", &text, language);
            let edit = block.edit(&text, &[], &[path.into()], ImportLayout::default());
            assert_eq!(applied(&text, edit), expected, "{text}");
        }
    }
}

/// REQ-9931: ordering a block hands no import another one's comment, so a
/// block with a comment on an import's line is left as it is.
#[test]
fn a_comment_on_the_line_of_an_import_stops_organize() {
    for (language, text) in [
        (
            Java,
            "import b.B;\nimport a.A; /* keep A\n on two lines */\nclass X {}",
        ),
        (
            Java,
            "import b.B;\nimport a.A; /* 1 */ /* 2\n */ // 3\nclass X {}",
        ),
        (Java, "/* keep B */ import b.B;\nimport a.A;\nclass X {}"),
        (Java, "import b.B; import a.A; /* keep A */ class X {}"),
        (Kotlin, "import b.B\nimport a.A /* keep\n A */\nclass X"),
        (
            Kotlin,
            "import b.B\nimport a.A /* keep /* nested */ A */\nclass X",
        ),
    ] {
        for text in [text.to_owned(), text.replace('\n', "\r\n")] {
            let block = ImportBlock::from_text("A", &text, language);
            for remove in [&[][..], &[1]] {
                let edit = block.organize(&text, remove, ImportLayout::default());
                assert_eq!(edit, None, "{text}");
            }
        }
    }
}

/// REQ-9931: a comment on its own line below the block and the documentation
/// of the declaration below it are no import's, and stop nothing.
#[test]
fn a_comment_of_the_code_below_leaves_organize_alone() {
    for (language, text, expected) in [
        (
            Java,
            "import b.B;\nimport a.A;\n/* About X,\n at length. */\nclass X {}",
            "import a.A;\nimport b.B;\n/* About X,\n at length. */\nclass X {}",
        ),
        (
            Java,
            "import b.B;\nimport a.A; /** Doc\n of X. */\nclass X {}",
            "import a.A;\nimport b.B; /** Doc\n of X. */\nclass X {}",
        ),
        (
            Kotlin,
            "import b.B\nimport a.A /** Doc. */ class X",
            "import a.A\nimport b.B /** Doc. */ class X",
        ),
        // A comment inside an import moves with it.
        (
            Java,
            "import b.B;\nimport a./* why */A;\nclass X {}",
            "import a./* why */A;\nimport b.B;\nclass X {}",
        ),
    ] {
        let block = ImportBlock::from_text("A", text, language);
        let edit = block.organize(text, &[], ImportLayout::default());
        assert_eq!(applied(text, edit), expected);
    }
}

/// REQ-9934: an added import goes past the comments that end a line, wherever
/// they end, and before those that start the line of the import below.
#[test]
fn an_added_import_leaves_each_comment_with_its_import() {
    assert_added(&[
        (
            Java,
            "import a.A; /* keep A\n on two lines */\nclass X {}",
            "b.B",
            "import a.A; /* keep A\n on two lines */\nimport b.B;\nclass X {}",
        ),
        (
            Java,
            "import a.A; /* 1\n */ /* 2 */ // 3\nclass X {}",
            "b.B",
            "import a.A; /* 1\n */ /* 2 */ // 3\nimport b.B;\nclass X {}",
        ),
        (
            Kotlin,
            "import a.A /* one\n /* two */ three */\nclass X",
            "b.B",
            "import a.A /* one\n /* two */ three */\nimport b.B\nclass X",
        ),
        (
            Java,
            "/* c */ import c.C;\nclass X {}",
            "b.B",
            "import b.B;\n/* c */ import c.C;\nclass X {}",
        ),
        (
            Java,
            "import a.A; /* a */ import c.C; // c\nclass X {}",
            "b.B",
            "import a.A; /* a */ import b.B;\nimport c.C; // c\nclass X {}",
        ),
        (
            Java,
            "import a.A; /* a */ import c.C; // c\nclass X {}",
            "d.D",
            "import a.A; /* a */ import c.C; // c\nimport d.D;\nclass X {}",
        ),
        (
            Java,
            "package p; /* two\n lines */\nclass X {}",
            "b.B",
            "package p; /* two\n lines */\n\nimport b.B;\nclass X {}",
        ),
        (
            Java,
            "import a.A; /** Doc\n of X. */\nclass X {}",
            "b.B",
            "import a.A;\nimport b.B; /** Doc\n of X. */\nclass X {}",
        ),
    ]);
}

/// An import added inside a comment that never closes would be lost.
#[test]
fn an_added_import_stays_out_of_an_unterminated_comment() {
    assert_added(&[
        (
            Java,
            "import a.A; /* open\nclass X {}",
            "b.B",
            "import a.A;\nimport b.B; /* open\nclass X {}",
        ),
        (
            Kotlin,
            "import a.A /* open /* nested */\nclass X",
            "b.B",
            "import a.A\nimport b.B /* open /* nested */\nclass X",
        ),
    ]);
}

/// Kotlin ends an import with a line break or a semicolon, so code that
/// follows on the line goes to the next one.
#[test]
fn a_kotlin_import_added_before_code_ends_its_line() {
    assert_added(&[
        (
            Kotlin,
            "import a.A; class X",
            "b.B",
            "import a.A;\nimport b.B\n class X",
        ),
        (
            Kotlin,
            "package p; class X",
            "b.B",
            "package p;\n\nimport b.B\n class X",
        ),
        (
            Java,
            "import a.A; class X {}",
            "b.B",
            "import a.A;\nimport b.B; class X {}",
        ),
    ]);
}

/// REQ-1442: an import that gets a new path takes every comment on its line
/// along, those before and inside it included.
#[test]
fn a_repathed_import_takes_each_of_its_comments_along() {
    for (language, text, expected) in [
        (
            Java,
            "import a.A; /* why\n so */\nimport b.B;\nclass X {}",
            "import b.B;\nimport c.A; /* why\n so */\nclass X {}",
        ),
        (
            Java,
            "/* why */ import a.A;\nimport b.B;\nclass X {}",
            "import b.B;\n/* why */ import c.A;\nclass X {}",
        ),
        (
            Java,
            "/* why */ import a.A;\nclass X {}",
            "/* why */ import c.A;\nclass X {}",
        ),
        (
            Java,
            "import a.A; /* a */ import b.B; // b\nclass X {}",
            " import b.B; // b\nimport c.A; /* a */\nclass X {}",
        ),
        (
            Java,
            "import a./* in */A; // out\nimport b.B;\nclass X {}",
            "import b.B;\nimport c.A; /* in */ // out\nclass X {}",
        ),
        (
            Java,
            "import a./* in */A;\nimport b.B;\nclass X {}",
            "import b.B;\nimport c.A; /* in */\nclass X {}",
        ),
        (
            Kotlin,
            "import a.A /* one\n /* two */ */ // three\nimport b.B\nclass X",
            "import b.B\nimport c.A /* one\n /* two */ */ // three\nclass X",
        ),
    ] {
        for crlf in [false, true] {
            let [text, expected] = [text, expected].map(|text| {
                if crlf {
                    text.replace('\n', "\r\n")
                } else {
                    text.to_owned()
                }
            });
            let block = ImportBlock::from_text("A", &text, language);
            let layout = ImportLayout::default();
            let edit = block.edit_repathing(&text, &[], &[], &[(0, "c.A".into())], layout);
            assert_eq!(applied(&text, edit), expected, "{text}");
        }
    }
}

/// An import that replaces the only one goes above the comment that stays.
#[test]
fn a_removed_import_leaves_its_comments() {
    let text = "/* c */ import a.A; /* d\n e */\nclass X {}";
    let block = ImportBlock::from_text("A", text, Java);
    let edit = block.edit(text, &[0], &["b.B".into()], ImportLayout::default());
    assert_eq!(
        applied(text, edit),
        "import b.B;\n/* c */  /* d\n e */\nclass X {}"
    );
}

/// The import that ordering puts last ends the line for the code there.
#[test]
fn organize_keeps_the_code_after_a_kotlin_block_apart() {
    let text = "import b.B\nimport a.A; class X";
    let organized = "import a.A;\nimport b.B\n class X";
    for (text, expected) in [(text, organized), (organized, organized)] {
        let block = ImportBlock::from_text("A", text, Kotlin);
        let edit = block.organize(text, &[], ImportLayout::default());
        assert_eq!(applied(text, edit), expected);
    }
}
