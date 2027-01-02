// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_symbols::body_classes::{body_class_at, body_class_members};
use vlie_salsa::TestDb;
use vlie_syntax_kind::SyntaxKind;

#[test]
fn non_property_constructor_param_does_not_shadow_body_property() {
    let (mut db, file) = TestDb::single_kotlin("fun f() { class Local(x: Int) { val x = 1 } }\n");
    db.seal_workspace();
    let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
    let local_tok = root
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.text() == "Local")
        .expect("Local token");
    let tid = body_class_at(db.db(), file, local_tok.text_range().start()).expect("Local TypeId");
    let (_, members) = body_class_members(db.db(), tid).expect("Local members");
    assert_eq!(members.len(), 2);
    assert!(
        members
            .iter()
            .any(|(_, node)| node.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
    );
    assert_eq!(
        members
            .iter()
            .filter(|(_, node)| node.kind() == SyntaxKind::KT_PROPERTY_DECL)
            .count(),
        1
    );
    assert!(
        !members
            .iter()
            .any(|(_, node)| node.kind() == SyntaxKind::KT_CLASS_PARAM)
    );
}
