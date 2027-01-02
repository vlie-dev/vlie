// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! An ambiguous `super` follows an edit of the file that declares a supertype.

use vlie_analysis_declarations_kotlin::semantic::receivers::KotlinAmbiguousSuperCheck;
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::TestDb;

use crate::marked::reports_of;

#[test]
fn super_call_ambiguity_follows_an_override_edited_into_another_file() {
    const INHERITS: &str = "abstract class Base : Contract";
    const OVERRIDES: &str =
        "abstract class Base : Contract { override fun value(): String = \"base\" }";
    const DERIVED: &str =
        "interface Default : Contract { override fun value(): String = \"value\" }
             class Derived : Base(), Default {
                 override fun value(): String = super.value()
             }";
    let mut db = TestDb::new();
    db.add_file_at(
        "Contract.kt",
        "interface Contract { fun value(): String }",
        Language::Kotlin,
    );
    let (base, _) = db.add_file_at("Base.kt", INHERITS, Language::Kotlin);
    let (derived, _) = db.add_file_at("Derived.kt", DERIVED, Language::Kotlin);
    db.seal_workspace();
    let ambiguous = |db: &TestDb| reports_of(db, derived, Box::new(KotlinAmbiguousSuperCheck));

    assert_eq!(ambiguous(&db), [], "`Default` holds the one implementation");
    db.set_file_text(base, OVERRIDES);
    let member = DERIVED.rfind("value").expect("the member");
    assert_eq!(
        ambiguous(&db),
        [(
            member,
            member + "value".len(),
            DiagnosticKind::KAmbiguousSuper,
            vec!["value".to_string()]
        )],
        "`Base` and `Default` both implement"
    );
    db.set_file_text(base, INHERITS);
    assert_eq!(ambiguous(&db), [], "`Base` inherits the abstract one again");
}
