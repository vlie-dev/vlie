// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use vlie_core::Language;
use vlie_salsa::TestDb;

use vlie_ide_completion::completion::completion;

/// Kotlin names the supertype and the class `super` stands for, and a
/// protected member of another package is accessible through each form.
#[test]
fn a_qualified_super_reaches_a_protected_member() {
    for receiver in ["super", "super<Base>", "super@D", "super<Base>@D"] {
        let mut db = TestDb::new();
        db.add_kotlin("package p\nopen class Base { protected open fun hidden() {} }\n");
        let before = format!(
            "package q\nimport p.Base\nclass D : Base() {{\n    fun f() {{\n        {receiver}."
        );
        let text = format!("{before}\n    }}\n}}\n");
        let file = db.add_file_lang(&text, Language::Kotlin).0;
        db.seal_workspace();
        let found = completion(db.db(), file, TextSize::of(before.as_str()));
        assert!(
            found.items.iter().any(|item| item.label == "hidden"),
            "{receiver}: {:?}",
            found.items.iter().map(|i| &i.label).collect::<Vec<_>>()
        );
    }
}
