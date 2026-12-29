// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::TestDb;

use super::*;

#[test]
fn aliased_uses_finds_short_string_template_reference() {
    let mut db = TestDb::new();
    db.add_kotlin("package lib\nval pad = \"x\"\n");
    let (file, _) = db.add_kotlin(
        "package app\nimport lib.pad as fill\nfun use(): String = \"$fill\"\n",
    );
    db.seal_workspace();
    let db_ref = db.db();
    let top = vlie_def::source_package_members(db_ref, file.file_id(db_ref), "lib", "pad");
    let first = top.first().expect("lib.pad");
    let decl = crate::navigation::type_decl(
        db_ref,
        crate::navigation::view_of(db_ref, file),
        first.facade,
    );
    let member = decl
        .member(db_ref, first.item_index)
        .expect("pad member");
    let symbol = crate::symbol::declared_symbol(
        db_ref,
        crate::navigation::view_of(db_ref, file),
        &crate::symbol::member_symbol(first.facade, &member),
    );
    let uses = aliased_uses(db_ref, file, &symbol);
    let text = file.content(db_ref);
    let texts: Vec<&str> = uses.iter().map(|r| &text[*r]).collect();
    assert_eq!(texts, ["fill"]);
}
