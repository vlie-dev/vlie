// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlied_engine::{strict::*, CheckError};
use vlie_vfs::Vfs;

#[test]
fn strict_check_reports_injected_arena_violation_in_each_language() {
    let _cache = crate::engine_test_cache();
    for (mut db, file, path) in [
        {
            let (db, file) =
                vlie_salsa::TestDb::single_java("class A { int broken() { return 1; } }");
            (db, file, "A.java")
        },
        {
            let (db, file) = vlie_salsa::TestDb::single_kotlin("fun broken(): Int = 1");
            (db, file, "B.kt")
        },
    ] {
        db.seal_workspace();
        let root = tempfile::tempdir().unwrap();
        let file_path = root.path().join(path);
        let mut vfs = Vfs::new();
        let id = vfs.intern_file(&file_path, vlie_vfs::FileLanguage::from_path(&file_path));
        assert_eq!(id, file.file_id(db.db()));
        validate_files(db.db(), &vfs, root.path(), &[id]).unwrap();
        let error = validate_files_with(db.db(), &vfs, root.path(), &[id], &|| false, |body| {
            // Corrupt a private copy without mutating the memoized HIR.
            let mut body = body.clone();
            if body.body_expr.is_some() {
                body.exprs = Default::default();
            }
            vlie_hir_queries::validate_body(&body)
        })
        .unwrap_err();
        let CheckError::Structural(message) = error else {
            panic!("expected structural error, got {error}");
        };
        assert!(
            message.lines().any(|message| message.contains(path)
                && message.contains("broken")
                && message.contains("ExprId")),
            "{message}"
        );
    }
}
