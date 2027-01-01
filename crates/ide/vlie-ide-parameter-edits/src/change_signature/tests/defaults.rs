// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn a_default_that_reads_its_neighbor_in_a_string_template_cannot_move_before_it() {
    for template in ["\"$a\"", "\"${a}\""] {
        let source = format!("fun f(a: Int, b: String = {template}) {{}}");
        assert!(
            !titles("a.kt", &source, "a: Int")
                .iter()
                .any(|title| title.ends_with(RIGHT)),
            "{source}"
        );
        let writer = workspace("a.kt", &source);
        let db = writer.test_db().db();
        let file = writer.source_file(0);
        let at = file.content(db).find("a: Int").unwrap();
        let (declaration, index) = Declaration::at(
            db,
            file,
            TextRange::empty(rowan::TextSize::try_from(at).unwrap()),
        )
        .unwrap();
        assert_eq!(
            declaration.check_default_order(index),
            Err(Refusal::DefaultDependency)
        );
    }
}
