// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use vlie_core::Language;
use vlie_salsa::{SourcePaths, TestDb};

use smol_str::SmolStr;
use vlie_source_index::source_path::{on_source_path, package_on_source_path};

#[test]
fn source_path_handles_empty_entry_and_default_package() {
    let mut db = TestDb::new();
    let (_, user_id) = db.add_file_at("/app/Main.java", "class Main {}", Language::Java);
    let (_, rel_root_id) = db.add_file_at("Top.java", "class Top {}", Language::Java);
    let (_, rel_pkg_id) =
        db.add_file_at("p/q/Rel.java", "package p.q; class Rel {}", Language::Java);
    let (_, dir_root_id) =
        db.add_file_at("/sp/Default.java", "class Default {}", Language::Java);
    let (_, dir_pkg_id) = db.add_file_at(
        "/sp/a/b/Sub.java",
        "package a.b; class Sub {}",
        Language::Java,
    );
    db.seal_workspace();

    let sp = SourcePaths::new(
        db.db(),
        BTreeMap::new(),
        Some(vec![SmolStr::new(""), SmolStr::new("/sp")]),
        BTreeSet::from([rel_root_id, rel_pkg_id, dir_root_id, dir_pkg_id]),
    );
    db.db_mut().set_source_paths(sp);

    // `on_source_path` accepts relative paths under the empty entry `""`
    // and paths under `/sp`, while rejecting unrelated absolute paths.
    assert!(on_source_path(db.db(), user_id, "Top.java"));
    assert!(on_source_path(db.db(), user_id, "p/q/Rel.java"));
    assert!(on_source_path(db.db(), user_id, "/sp/Default.java"));
    assert!(on_source_path(db.db(), user_id, "/sp/a/b/Sub.java"));
    assert!(!on_source_path(db.db(), user_id, "/other/Foo.java"));
    assert!(!on_source_path(db.db(), user_id, ""));

    // `package_on_source_path` handles default package `""` and nested
    // packages under both empty and non-empty entries without double slashes.
    assert!(package_on_source_path(db.db(), user_id, ""));
    assert!(package_on_source_path(db.db(), user_id, "p.q"));
    assert!(package_on_source_path(db.db(), user_id, "a.b"));
    assert!(!package_on_source_path(db.db(), user_id, "p"));
    assert!(!package_on_source_path(db.db(), user_id, "missing"));

    // Non-empty entry alone also detects its top-level default package.
    let sp_non_empty = SourcePaths::new(
        db.db(),
        BTreeMap::new(),
        Some(vec![SmolStr::new("/sp")]),
        BTreeSet::from([dir_root_id, dir_pkg_id]),
    );
    db.db_mut().set_source_paths(sp_non_empty);
    assert!(package_on_source_path(db.db(), user_id, ""));
    assert!(package_on_source_path(db.db(), user_id, "a.b"));
    assert!(!package_on_source_path(db.db(), user_id, "p.q"));
    assert!(!on_source_path(db.db(), user_id, "Top.java"));
}
