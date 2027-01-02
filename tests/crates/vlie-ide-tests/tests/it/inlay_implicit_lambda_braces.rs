// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_mocks::TestDb;

use rowan::{TextRange, TextSize};
use vlie_ide_decorations::inlay_hints::{HintKinds, inlay_hints};

/// An `it` hint goes right after its lambda's `{`, past the trivia the
/// lambda node's range starts with.
#[test]
fn an_it_hint_goes_after_the_lambdas_brace() {
    let text = "fun f() {\n    val h: (Int) -> Int = /* one */ { 2 }\n    val k: (Int) -> Int =  {\n it }\n}\n";
    let mut db = TestDb::new();
    let file = db.add_kotlin(text).0;
    db.seal_workspace();
    let braces: Vec<usize> = text
        .match_indices('{')
        .skip(1)
        .map(|(at, _)| at + 1)
        .collect();
    let range = TextRange::at(0.into(), TextSize::of(text));
    let found: Vec<_> = inlay_hints(db.db(), file, range, HintKinds::default())
        .into_iter()
        .filter(|hint| hint.label().starts_with("it: "))
        .map(|hint| usize::from(hint.offset))
        .collect();
    assert_eq!(found, braces);
}
