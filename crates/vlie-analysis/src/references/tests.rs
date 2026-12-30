// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use vlie_salsa::TestDb;

#[test]
fn reference_entries_are_sorted_deterministically_by_range_and_kind() {
    use rowan::{TextRange, TextSize};

    let at = |start, end| TextRange::new(TextSize::from(start), TextSize::from(end));
    let mut forward = vec![
        (at(10, 15), ReferenceKind::Operator),
        (at(10, 12), ReferenceKind::Write),
        (at(10, 12), ReferenceKind::Read),
    ];
    let mut reversed = forward.clone();
    reversed.reverse();
    sort_references(&mut forward);
    sort_references(&mut reversed);
    assert_eq!(forward, reversed);
    assert_eq!(
        forward,
        [
            (at(10, 12), ReferenceKind::Read),
            (at(10, 12), ReferenceKind::Write),
            (at(10, 15), ReferenceKind::Operator),
        ]
    );
}

#[test]
fn shared_index_resolves_javadoc_references_to_declarations() {
    let text = "interface Holder {\n    void member(int a);\n    /** {@link Holder#member(int)} {@link Missing} */\n    void documented();\n    /// [#member]\n    void markdown();\n}";
    let (mut db, file) = TestDb::single_java(text);
    db.seal_workspace();
    let db = db.db();
    let index = file_references(db, file);
    let offset = rowan::TextSize::try_from(text.find("member(int a)").unwrap()).unwrap();
    let member = crate::navigation::symbol_at(db, file, offset).expect("member declaration");
    assert!(index.of(&member).is_empty());
    assert_eq!(
        index
            .documentation_of(&member)
            .iter()
            .map(|range| &text[*range])
            .collect::<Vec<_>>(),
        ["Holder#member(int)", "#member"]
    );
}
