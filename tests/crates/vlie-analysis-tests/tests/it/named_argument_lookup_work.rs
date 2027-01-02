// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_symbols::argument_labels::{Callee, LABEL_PROBES, named, parameters};

#[test]
fn named_arguments_probe_each_label_once() {
    let names = (0..20).map(|i| format!("v{i}")).collect::<Vec<_>>();
    let args = names
        .iter()
        .map(|name| format!("val {name}: Int"))
        .collect::<Vec<_>>();
    let (mut fixture, _) =
        vlie_test_mocks::TestDb::single_kotlin(&format!("class C({})", args.join(", ")));
    fixture.seal_workspace();
    let db = fixture.db();
    let owner = vlie_declaration_index::resolve_type_id(db, "", "C").unwrap();
    let declared = parameters(db, Callee::new(db, owner, None, true));
    LABEL_PROBES.set(0);
    for name in names.iter().rev() {
        assert!(named(&declared, name).is_some());
    }
    assert_eq!(LABEL_PROBES.get(), names.len());
}
