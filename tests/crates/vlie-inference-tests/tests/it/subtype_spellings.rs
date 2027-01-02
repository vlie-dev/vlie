// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::Language;
use vlie_test_mocks::TestDb;

use vlie_type_hierarchy::subtypes::workspace::{
    spellings_through_aliases, workspace_spelled_subtypes,
};

/// A Kotlin typealias of a name spells it too.
#[test]
fn a_typealias_spells_its_type() {
    let mut db = TestDb::new();
    let text = "package p\ninterface Callback\ntypealias Handler = Callback\n";
    db.add_file_at("src/p/Decl.kt", text, Language::Kotlin);
    db.seal_workspace();
    let spelled = workspace_spelled_subtypes(db.db());
    assert_eq!(
        spellings_through_aliases(&spelled, "Callback".into()),
        ["Callback", "Handler"]
    );
}
