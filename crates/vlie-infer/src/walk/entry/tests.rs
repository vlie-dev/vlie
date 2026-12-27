// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_def::ItemLoc;
use vlie_hir::FunctionLoc;
use vlie_salsa::TestDb;
use vlie_types::Nullability;

use super::*;

#[test]
fn java_field_initializer_reads_normalized_written_target() {
    let mut fixture = TestDb::new();
    fixture.add_java("package androidx.annotation; public @interface Nullable {}");
    let (file, id) = fixture
        .add_java("import androidx.annotation.Nullable; class C { @Nullable C value = null; }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, id, ItemLoc::top_level(0), 0);
    let body = vlie_hir::function_body(db, func);
    let imports = vlie_resolve::import_map::file_import_map(db, file);
    let ctx = InferenceContext::new(db, func, body, imports);
    assert_eq!(
        java_field_type(&ctx).unwrap().nullability(db),
        Nullability::Nullable
    );
}
