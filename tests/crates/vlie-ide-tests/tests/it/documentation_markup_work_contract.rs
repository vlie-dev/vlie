// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_ide_declaration_rendering::hover::{node_documentation, take_documentation_work};
use vlie_parse_queries::SyntaxNode;
use vlie_test_mocks::TestDb;

/// The Markdown of the doc comment `raw` on a class of `language`.
fn shown(language: Language, raw: &str) -> String {
    let text = format!("{raw}\nclass Documented {{}}\n");
    let mut db = TestDb::new();
    let file = db.add_file_lang(&text, language).0;
    db.seal_workspace();
    let parse = vlie_parse_queries::queries::diet_cst(db.db(), file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let nodes = vlie_item_tree::declaration_nodes(&root, language);
    node_documentation(&nodes[0], language).unwrap_or_default()
}

/// Every search for what ends a piece of markup reads a part of the comment
/// once: the text that all searches read grows as the comment does, for
/// markup that no text ends and for markup inside code that has an end.
#[test]
fn malformed_markup_is_read_a_bounded_number_of_times() {
    let pieces = [
        "<a ",
        "<pre ",
        "<pre>",
        "<code>",
        "</",
        "</pre",
        "<!--",
        "<!-- ",
        "-->",
        "{@",
        "{@code ",
        "{@a",
        "{@link A(",
        "{@return ",
        "{",
        "}",
        "&",
        "&lt",
        "`",
        "`` ` ",
        "``` ",
        "[",
        "[a`",
        "\\`",
        "\n@x ",
        "\n * <pre>\n * @x",
    ];
    for piece in pieces {
        let many = piece.repeat(2_000);
        let closed = piece.repeat(2_000) + &"}".repeat(2_000);
        for text in [
            many.clone(),
            closed,
            format!("<pre>{many}</pre>"),
            format!("<code>{many}</code> <"),
            format!("@return <pre>{many}</pre> {many}"),
            format!("{{@link A {many}}} {many}"),
        ] {
            for language in [Language::Java, Language::Kotlin] {
                take_documentation_work();
                shown(language, &format!("/**\n * {text}\n */"));
                let read = take_documentation_work();
                assert!(
                    read <= 12 * text.len(),
                    "{piece:?} in {language:?}: {read} of {}",
                    text.len()
                );
            }
        }
    }
}
