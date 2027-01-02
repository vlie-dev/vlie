// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_test_mocks::TestDb;

#[test]
fn super_call_ambiguity_follows_an_override_edited_into_another_file() {
    const INHERITS: &str = "abstract class Base : Contract";
    const OVERRIDES: &str =
        "abstract class Base : Contract { override fun value(): String = \"base\" }";
    let mut db = TestDb::new();
    db.add_file_at(
        "Contract.kt",
        "interface Contract { fun value(): String }",
        Language::Kotlin,
    );
    let (base, _) = db.add_file_at("Base.kt", INHERITS, Language::Kotlin);
    let (derived, _) = db.add_file_at(
        "Derived.kt",
        "interface Default : Contract { override fun value(): String = \"value\" }
             class Derived : Base(), Default {
                 override fun value(): String = super.value()
             }",
        Language::Kotlin,
    );
    db.seal_workspace();
    let ambiguous = |db: &TestDb| {
        vlie_analysis::all_diagnostics(db.db(), derived)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KAmbiguousSuper)
            .count()
    };
    assert_eq!(ambiguous(&db), 0, "`Default` holds the one implementation");
    db.set_file_text(base, OVERRIDES);
    assert_eq!(ambiguous(&db), 1, "`Base` and `Default` both implement");
    db.set_file_text(base, INHERITS);
    assert_eq!(ambiguous(&db), 0, "`Base` inherits the abstract one again");
}
