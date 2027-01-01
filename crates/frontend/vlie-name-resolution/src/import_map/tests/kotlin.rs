// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_salsa::TestDb;

use super::super::*;

#[test]
fn named_import_empty_kotlin_path() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin("import\nfun f() = 1");
    db.seal_workspace();
    let index = vlie_declaration_index::ScopedTypeIndex::new(db.db(), file);
    let mut explicit = FxHashMap::default();
    let mut diagnostics = Vec::new();
    resolve_kotlin_named_import(
        db.db(),
        &[],
        &SmolStr::default(),
        ImportAt {
            spans: None,
            position: 0,
        },
        &index,
        &mut explicit,
        &mut diagnostics,
    );
    assert!(explicit.is_empty());
    assert!(diagnostics.is_empty());
}
