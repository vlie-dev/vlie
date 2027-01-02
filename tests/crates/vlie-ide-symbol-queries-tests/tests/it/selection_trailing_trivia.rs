// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::NodeOrToken;
use vlie_ide_symbol_queries::{document::SyntaxDocument, selection_ranges};
use vlie_test_mocks::TestDb;

fn java(text: &str) -> (TestDb, SyntaxDocument) {
    let mut db = TestDb::new();
    let file = db.add_java(text).0;
    (db, SyntaxDocument::File(file))
}

/// A range ends at its node's last token that isn't trivia, past the
/// comments, blank lines and empty recovery nodes at its end.
#[test]
fn a_selection_leaves_out_what_trails_it() {
    let text = "class A {\n  void f() { g( }\n\n  // tail\n  /* more */\n}\n// after\n";
    let (db, file) = java(text);
    let root = file.root(db.db());
    for node in root.descendants() {
        let mut tokens = node
            .descendants_with_tokens()
            .filter_map(NodeOrToken::into_token)
            .filter(|token| !token.kind().is_trivia());
        let Some(first) = tokens.next() else {
            continue;
        };
        let last = tokens.last().unwrap_or_else(|| first.clone());
        let expected = first.text_range().cover(last.text_range());
        if node == root || expected.is_empty() {
            continue;
        }
        let chain = selection_ranges(db.db(), &file, &[expected.start()]);
        assert!(
            chain[0].contains(&expected) || expected == root.text_range(),
            "{node:?} {expected:?} {chain:?}"
        );
    }
}
