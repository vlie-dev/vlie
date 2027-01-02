// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use vlie_core::Language;
use vlie_salsa::{ModuleAssignments, SourcePaths};
use vlie_test_mocks::TestDb;

use smol_str::SmolStr;
use vlie_name_resolution::file_import_map;
use vlie_source_index::source_path::{
    file_without_class, module_on_source_path, on_source_path, package_on_source_path,
    simple_name_without_class,
};

#[test]
fn source_path_handles_empty_entry_and_default_package() {
    let mut db = TestDb::new();
    let (_, user_id) = db.add_file_at("/app/Main.java", "class Main {}", Language::Java);
    let (_, rel_root_id) = db.add_file_at("Top.java", "class Top {}", Language::Java);
    let (_, rel_pkg_id) =
        db.add_file_at("p/q/Rel.java", "package p.q; class Rel {}", Language::Java);
    let (_, dir_root_id) = db.add_file_at("/sp/Default.java", "class Default {}", Language::Java);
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

/// Covers `file_without_class`, `simple_name_without_class`,
/// `module_on_source_path`, per-module `entries_of` isolation, and normalized
/// root `"/"` and trailing-slash `"/sp/"` source-path entries.
#[test]
fn source_path_covers_missing_classes_modules_and_root_entries() {
    let mut db = TestDb::new();
    let (user_a, user_a_id) = db.add_file_at(
        "/mod_a/UserA.java",
        "package p;\nimport q.*;\nimport static r.Holder.*;\nclass UserA {}\n",
        Language::Java,
    );
    let (_, user_b_id) = db.add_file_at("/mod_b/UserB.java", "class UserB {}", Language::Java);
    // Under `/sp_a/` (note trailing slash tested below):
    let (_, good_cls) = db.add_file_at(
        "/sp_a/p/Good.java",
        "package p; class Good {}",
        Language::Java,
    );
    let (_, wrong_name) = db.add_file_at(
        "/sp_a/p/Expected.java",
        "package p; class Different {}",
        Language::Java,
    );
    let (_, wrong_pkg) = db.add_file_at(
        "/sp_a/p/WrongPkg.java",
        "package other; class WrongPkg {}",
        Language::Java,
    );
    let (_, star_missing) = db.add_file_at(
        "/sp_a/q/StarTarget.java",
        "package q; class NotStarTarget {}",
        Language::Java,
    );
    let (_, default_bad) = db.add_file_at(
        "/sp_a/DefaultBad.java",
        "class ActuallyOther {}",
        Language::Java,
    );
    let (_, mod_info_empty) = db.add_file_at(
        "/sp_a/module-info.java",
        "// no module declaration here",
        Language::Java,
    );
    // Under `/sp_b`: valid `module-info.java`.
    let (_, mod_info_valid) = db.add_file_at(
        "/sp_b/module-info.java",
        "module valid.mod {}",
        Language::Java,
    );
    // Under root `/`:
    let (_, root_file) = db.add_file_at("/RootOnly.java", "class OtherRoot {}", Language::Java);
    let (_, root_pkg_file) = db.add_file_at(
        "/rpkg/Member.java",
        "package rpkg; class Member {}",
        Language::Java,
    );
    db.seal_workspace();

    // Without source paths configured, every query returns empty/false.
    {
        let map_a = file_import_map(db.db(), user_a);
        assert!(file_without_class(db.db(), user_a_id, "p.Expected").is_none());
        assert!(simple_name_without_class(db.db(), user_a_id, &map_a, "Expected").is_none());
        assert!(!module_on_source_path(db.db(), user_a_id));
        assert!(!on_source_path(db.db(), user_a_id, "/sp_a/p/Good.java"));
        assert!(!package_on_source_path(db.db(), user_a_id, "p"));
    }

    // Configure per-module entries:
    // - `mod_a` (`user_a_id`) uses trailing-slash `/sp_a/` then `/sp_b`
    // - `mod_b` (`user_b_id`) uses `/sp_b` then root `/`
    let modules = ModuleAssignments::new(
        db.db(),
        BTreeMap::from([
            (user_a_id, SmolStr::new("mod_a")),
            (user_b_id, SmolStr::new("mod_b")),
        ]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(modules);
    let mut by_module = BTreeMap::new();
    by_module.insert(
        SmolStr::new("mod_a"),
        vec![SmolStr::new("/sp_a/"), SmolStr::new("/sp_b")],
    );
    by_module.insert(
        SmolStr::new("mod_b"),
        vec![SmolStr::new("/sp_b"), SmolStr::new("/")],
    );
    let sp = SourcePaths::new(
        db.db(),
        by_module,
        None,
        BTreeSet::from([
            good_cls,
            wrong_name,
            wrong_pkg,
            star_missing,
            default_bad,
            mod_info_empty,
            mod_info_valid,
            root_file,
            root_pkg_file,
        ]),
    );
    db.db_mut().set_source_paths(sp);

    // 1. `file_without_class` with trailing-slash entry `/sp_a/`.
    assert_eq!(file_without_class(db.db(), user_a_id, "p.Good"), None);
    assert_eq!(
        file_without_class(db.db(), user_a_id, "p.Expected"),
        Some(SmolStr::new("Expected.java"))
    );
    assert_eq!(
        file_without_class(db.db(), user_a_id, "p.WrongPkg"),
        Some(SmolStr::new("WrongPkg.java"))
    );
    assert_eq!(file_without_class(db.db(), user_a_id, "p.NoFile"), None);
    assert_eq!(
        file_without_class(db.db(), user_a_id, "DefaultBad"),
        Some(SmolStr::new("DefaultBad.java"))
    );

    // 2. `simple_name_without_class`: same-package first, then package star-imports;
    //    static star-imports are ignored.
    let map_a = file_import_map(db.db(), user_a);
    assert_eq!(
        simple_name_without_class(db.db(), user_a_id, &map_a, "Expected"),
        Some((SmolStr::new("p.Expected"), SmolStr::new("Expected.java")))
    );
    assert_eq!(
        simple_name_without_class(db.db(), user_a_id, &map_a, "StarTarget"),
        Some((
            SmolStr::new("q.StarTarget"),
            SmolStr::new("StarTarget.java")
        ))
    );
    assert_eq!(
        simple_name_without_class(db.db(), user_a_id, &map_a, "Good"),
        None
    );

    // 3. `module_on_source_path`: first entry with `module-info.java` wins!
    //    `user_a_id` finds `/sp_a/module-info.java` (empty -> false), even though
    //    `/sp_b/module-info.java` is valid; `user_b_id` starts at `/sp_b` (-> true).
    assert!(!module_on_source_path(db.db(), user_a_id));
    assert!(module_on_source_path(db.db(), user_b_id));

    // 4. Trailing-slash `/sp_a/` and root `/` entries in `on_source_path`,
    //    `package_on_source_path`, and `file_without_class`.
    assert!(on_source_path(db.db(), user_a_id, "/sp_a/p/Good.java"));
    assert!(!on_source_path(db.db(), user_a_id, "/sp_a/"));
    assert!(!on_source_path(db.db(), user_a_id, "/sp_a_other/Foo.java"));
    assert!(package_on_source_path(db.db(), user_a_id, ""));
    assert!(package_on_source_path(db.db(), user_a_id, "p"));

    assert!(on_source_path(db.db(), user_b_id, "/RootOnly.java"));
    assert!(on_source_path(db.db(), user_b_id, "/rpkg/Member.java"));
    assert!(!on_source_path(db.db(), user_b_id, "/"));
    assert!(!on_source_path(db.db(), user_b_id, "relative.java"));
    assert!(package_on_source_path(db.db(), user_b_id, ""));
    assert!(package_on_source_path(db.db(), user_b_id, "rpkg"));
    assert_eq!(
        file_without_class(db.db(), user_b_id, "RootOnly"),
        Some(SmolStr::new("RootOnly.java"))
    );
    assert_eq!(file_without_class(db.db(), user_b_id, "rpkg.Member"), None);
}

/// Verifies first-entry precedence across multiple source-path entries,
/// `module_on_source_path` when no `module-info.java` exists, default-package
/// `simple_name_without_class`, and unregistered file ids in `SourcePaths`.
#[test]
fn source_path_entry_precedence_and_absent_module_descriptor() {
    let mut db = TestDb::new();
    let (default_user, default_user_id) = db.add_file_at(
        "/app/DefaultUser.java",
        "class DefaultUser {}",
        Language::Java,
    );
    // First entry `/first` has `p/Shadowed.java` declaring `Other` (wrong class),
    // while second entry `/second` has `p/Shadowed.java` declaring `Shadowed`.
    // javac stops at the first matching entry on the source path.
    let (_, first_wrong) = db.add_file_at(
        "/first/p/Shadowed.java",
        "package p; class Other {}",
        Language::Java,
    );
    let (_, second_right) = db.add_file_at(
        "/second/p/Shadowed.java",
        "package p; class Shadowed {}",
        Language::Java,
    );
    // Default-package file under `/first` that declares the wrong class.
    let (_, default_wrong) = db.add_file_at("/first/Bare.java", "class NotBare {}", Language::Java);
    db.seal_workspace();

    let missing_file_id = vlie_core::FileId::new(999_999);
    let sp = SourcePaths::new(
        db.db(),
        BTreeMap::new(),
        Some(vec![SmolStr::new("/first"), SmolStr::new("/second")]),
        BTreeSet::from([first_wrong, second_right, default_wrong, missing_file_id]),
    );
    db.db_mut().set_source_paths(sp);

    // First entry wins even though second entry declares `p.Shadowed`.
    assert_eq!(
        file_without_class(db.db(), default_user_id, "p.Shadowed"),
        Some(SmolStr::new("Shadowed.java"))
    );
    // Reverse order: `/second` first finds the valid class and returns None.
    let sp_rev = SourcePaths::new(
        db.db(),
        BTreeMap::new(),
        Some(vec![SmolStr::new("/second"), SmolStr::new("/first")]),
        BTreeSet::from([first_wrong, second_right, default_wrong]),
    );
    db.db_mut().set_source_paths(sp_rev);
    assert_eq!(
        file_without_class(db.db(), default_user_id, "p.Shadowed"),
        None
    );

    // Default-package simple lookup resolves `Bare` -> `("Bare", "Bare.java")`.
    let map = file_import_map(db.db(), default_user);
    assert_eq!(
        simple_name_without_class(db.db(), default_user_id, &map, "Bare"),
        Some((SmolStr::new("Bare"), SmolStr::new("Bare.java")))
    );
    // No `module-info.java` anywhere on the source path -> false.
    assert!(!module_on_source_path(db.db(), default_user_id));

    // Shared `SourcePaths::entry_of` ranks absolute paths under `/sp` (index 1)
    // rather than an earlier empty relative entry `""` (index 0), agreeing
    // between `vlie-source-index` and `vlie-declaration-visibility`.
    let mixed = vec![
        SmolStr::new(""),
        SmolStr::new("/sp/"),
        SmolStr::new("/other"),
    ];
    assert_eq!(SourcePaths::entry_of(&mixed, "Rel.java"), Some(0));
    assert_eq!(SourcePaths::entry_of(&mixed, "/sp/Abs.java"), Some(1));
    assert_eq!(SourcePaths::entry_of(&mixed, "/other/X.java"), Some(2));
    assert_eq!(SourcePaths::entry_of(&mixed, "/sp"), None);
    assert_eq!(SourcePaths::entry_of(&mixed, ""), None);
    let root_entries = vec![SmolStr::new(""), SmolStr::new("/")];
    assert_eq!(SourcePaths::entry_of(&root_entries, "/Root.java"), Some(1));
    assert_eq!(SourcePaths::entry_of(&root_entries, "Rel.java"), Some(0));
    assert_eq!(SourcePaths::entry_of(&root_entries, "/"), None);

    // Regression: `vlie-declaration-visibility::compilation_distance` ranks
    // absolute paths under `/sp/` (index 1) and `/sp2` (index 2) rather than
    // collapsing both onto an earlier empty relative entry `""` (index 0).
    let mut rank_db = TestDb::new();
    let (_, caller) = rank_db.add_file_at("/app/Caller.java", "class Caller {}", Language::Java);
    let (_, rel_sp) = rank_db.add_file_at("Rel.java", "class Rel {}", Language::Java);
    let (_, sp1) = rank_db.add_file_at("/sp/A.java", "class A {}", Language::Java);
    let (_, sp2) = rank_db.add_file_at("/sp2/A.java", "class A {}", Language::Java);
    rank_db.seal_workspace();

    let main_id = vlie_salsa::CompilationId {
        module: SmolStr::new("app"),
        name: SmolStr::new("main"),
    };
    let mut by_file = BTreeMap::new();
    by_file.insert(caller, main_id.clone());
    let mut compilations = BTreeMap::new();
    compilations.insert(main_id.clone(), vlie_salsa::Compilation::default());
    let fc = vlie_salsa::FileCompilations::new(rank_db.db(), by_file, compilations);
    rank_db.db_mut().set_file_compilations(fc);
    let rank_sp = SourcePaths::new(
        rank_db.db(),
        BTreeMap::new(),
        Some(vec![
            SmolStr::new(""),
            SmolStr::new("/sp/"),
            SmolStr::new("/sp2"),
        ]),
        BTreeSet::from([rel_sp, sp1, sp2]),
    );
    rank_db.db_mut().set_source_paths(rank_sp);

    let d_rel = vlie_declaration_visibility::compilation_distance(rank_db.db(), &main_id, rel_sp)
        .expect("relative source-path file must be visible");
    let d_sp1 = vlie_declaration_visibility::compilation_distance(rank_db.db(), &main_id, sp1)
        .expect("/sp/ file must be visible");
    let d_sp2 = vlie_declaration_visibility::compilation_distance(rank_db.db(), &main_id, sp2)
        .expect("/sp2 file must be visible");
    assert!(
        d_rel < d_sp1 && d_sp1 < d_sp2,
        "expected d_rel ({d_rel}) < d_sp1 ({d_sp1}) < d_sp2 ({d_sp2}) under [\"\", \"/sp/\", \"/sp2\"]"
    );
}
