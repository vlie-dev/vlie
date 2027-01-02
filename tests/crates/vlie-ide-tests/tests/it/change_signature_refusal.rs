// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression test for change-signature receiver overload refusal.

use vlie_ide_change_signature::refactor_signature::{ChangeSignatureOptions, change_signature};
use vlie_ide_edit::formatting::FormatOptions;
use vlie_ide_edit::transaction::TransactionError;
use vlie_ide_parameter_edits::change_signature::Refusal;
use vlie_ide_symbol_queries::navigation::symbol_at;
use vlie_test_mocks::TestDb;

/// A call on a subclass sees the overloads the subclass adds.
#[test]
fn a_new_name_must_not_meet_an_overload_of_the_receiver() {
    for call in ["b.f(1)", "b.<String>f(1)", "make().f(1)"] {
        let source = format!(
            "class A {{ <T> void f(long a) {{}} }}
class B extends A {{ void g(int a) {{}} }}
class U {{ B make() {{ return null; }} void h(B b) {{ {call}; }} }}"
        );
        let mut fixture = TestDb::new();
        let (file, _) = fixture.add_java(&source);
        fixture.seal_workspace();
        let db = fixture.db();
        let at = u32::try_from(source.find("f(long").unwrap()).unwrap();
        let symbol = symbol_at(db, file, at.into()).unwrap();
        let options = ChangeSignatureOptions {
            name: Some("g".into()),
            ..ChangeSignatureOptions::default()
        };
        assert_eq!(
            change_signature(db, file, symbol, &options, &FormatOptions::default()),
            Err(TransactionError::Refused(Refusal::OtherOverload(
                "g".into()
            ))),
            "{call}"
        );
    }
}
