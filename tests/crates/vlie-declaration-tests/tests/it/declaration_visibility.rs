// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public declaration visibility and source descriptor queries.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_declaration_index::{class_view_for_walk, resolve_type_id, resolve_type_id_in_view};
use vlie_declaration_visibility::{
    ArchiveSet, ClassViewKey, ViewDependence, archives_in, module_import_packages,
    owning_module_info_file, package_info_file,
};
use vlie_test_mocks::TestDb;

/// A projected view reads only selected copies within its scope, even
/// when a caller supplies positions out of order or outside the pool.
#[test]
fn projected_view_handles_invalid_archive_positions() {
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, JarEntry};

    let mut fixture = TestDb::new();
    let id = CompilationId {
        module: "m".into(),
        name: "main".into(),
    };
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/java-fixtures.jar");
    let jars = [
        JarEntry::new(path, [0; 16]),
        JarEntry::new("other.jar".into(), [0; 16]),
    ];
    let pool = vlie_salsa::ClasspathInput::new(fixture.db(), Arc::from(jars));
    fixture.db_mut().set_classpath(pool);
    let compilations = FileCompilations::new(
        fixture.db(),
        BTreeMap::new(),
        BTreeMap::from([(
            id.clone(),
            Compilation {
                archives: Some(Arc::from([])),
                ..Compilation::default()
            },
        )]),
    );
    fixture.db_mut().set_file_compilations(compilations);
    let db = fixture.db();
    let scope = ArchiveSet::new(db, &[1, u32::MAX, 0, 1][..]);
    let view = class_view_for_walk(
        db,
        ClassViewKey::of_compilation(db, id),
        ViewDependence::Copies(scope),
    );
    assert!(archives_in(db, view).is_empty());
    assert!(resolve_type_id(db, "com.example", "Box").is_some());
    assert!(resolve_type_id_in_view(db, view, "com.example", "Box").is_none());
}

/// The schema's two property slots per column share the same type parameter
/// and retain the body-relative declaration identity.
#[test]
fn dataframe_schema_decl_preserves_column_slots_and_identity() {
    use vlie_declaration_index::type_decl;
    use vlie_salsa::{DeclOrigin, FqName, TypeId};

    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_kotlin("val rows = columns() ");
    let origin = DeclOrigin::Schema {
        location: vlie_salsa::SchemaLocation {
            file,
            top_level: Some(0),
            nesting: Box::default(),
            owner: vlie_salsa::BodyOwner::Member(0),
            inner: Box::default(),
            call: 0,
        },
        columns: Arc::from(["price".into(), "count".into()]),
    };
    let fqn = FqName::from_segments("", &["<schema>"]);
    let tid = TypeId::new(fixture.db(), origin.clone(), fqn);
    let decl = type_decl(fixture.db(), tid);
    assert_eq!(decl.origin(), origin);
    assert_eq!(
        decl.kind(fixture.db()),
        vlie_declaration_types::DeclKind::Interface
    );
    assert_eq!(decl.type_params(fixture.db()).len(), 2);
    let members = decl.members(fixture.db());
    assert_eq!(members.len(), 4);
    for (index, name) in ["price", "price", "count", "count"].into_iter().enumerate() {
        assert_eq!(members[index].member_index, index as u32);
        assert_eq!(members[index].name.as_str(), name);
    }
    let scalar = decl.member_type_ref(fixture.db(), 0).unwrap();
    assert!(
        matches!(scalar, vlie_item_tree::TypeRef::TypeVariable { ref name, .. } if name.as_str() == "T0")
    );
    assert!(matches!(
        decl.member_type_ref(fixture.db(), 1),
        Some(vlie_item_tree::TypeRef::Named { name, type_args, .. })
            if name.as_str() == "DataColumn" && type_args.as_ref() == [scalar]
    ));
    assert!(decl.member(fixture.db(), 4).is_none());
}

#[test]
fn project_module_exports_transitive_and_qualified() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/core/module-info.java",
        "module mod.core { exports com.core.api; exports com.core.friend to mod.app; }",
        Language::Java,
    );
    db.add_file_at(
        "/w/mid/module-info.java",
        "module mod.mid { requires transitive mod.core; exports com.mid.api; }",
        Language::Java,
    );
    db.add_file_at(
        "/w/app/module-info.java",
        "module mod.app { requires mod.mid; }",
        Language::Java,
    );
    let (_, app_file) = db.add_file_at(
        "/w/app/Use.java",
        "import module mod.mid; class Use {}",
        Language::Java,
    );
    db.add_file_at(
        "/w/other/module-info.java",
        "module mod.other { requires mod.mid; }",
        Language::Java,
    );
    let (_, other_file) = db.add_file_at(
        "/w/other/Use.java",
        "import module mod.mid; class Use {}",
        Language::Java,
    );
    let (_, unnamed_file) = db.add_file_at(
        "/w/unnamed/Use.java",
        "import module mod.mid; class Use {}",
        Language::Java,
    );
    db.seal_workspace();

    let app_pkgs =
        module_import_packages(db.db(), app_file, "mod.mid").expect("mod.mid resolves for mod.app");
    assert_eq!(
        app_pkgs.as_ref(),
        &[
            SmolStr::new("com.mid.api"),
            SmolStr::new("com.core.api"),
            SmolStr::new("com.core.friend"),
        ]
    );

    let other_pkgs = module_import_packages(db.db(), other_file, "mod.mid")
        .expect("mod.mid resolves for mod.other");
    assert_eq!(
        other_pkgs.as_ref(),
        &[SmolStr::new("com.mid.api"), SmolStr::new("com.core.api")]
    );

    let unnamed_pkgs = module_import_packages(db.db(), unnamed_file, "mod.mid")
        .expect("mod.mid resolves for unnamed");
    assert_eq!(
        unnamed_pkgs.as_ref(),
        &[SmolStr::new("com.mid.api"), SmolStr::new("com.core.api")]
    );
}

#[test]
fn cyclic_transitive_requires_terminates() {
    let mut db = TestDb::new();
    db.add_file_at(
        "/w/a/module-info.java",
        "module a { requires transitive b; exports pa; }",
        Language::Java,
    );
    db.add_file_at(
        "/w/b/module-info.java",
        "module b { requires transitive a; exports pb; }",
        Language::Java,
    );
    let (_, use_file) = db.add_file_at("/w/u/Use.java", "class Use {}", Language::Java);
    db.seal_workspace();

    let pkgs = module_import_packages(db.db(), use_file, "a").expect("module a resolves");
    assert_eq!(pkgs.as_ref(), &[SmolStr::new("pa"), SmolStr::new("pb")]);
}

/// REQ-2856: `import module` of another module brings in what its main
/// descriptor exports, and in a test source of the module itself what
/// the test descriptor it is compiled against exports.
#[test]
fn a_test_descriptors_exports_reach_only_its_own_compilation() {
    let mut db = TestDb::new();
    let (_, main) = db.add_file_at(
        "/w/a/main/module-info.java",
        "module a { exports a.api; }",
        Language::Java,
    );
    let (_, test) = db.add_file_at(
        "/w/a/test/module-info.java",
        "module a { requires transitive kit; exports a.testkit; }",
        Language::Java,
    );
    let (_, test_use) = db.add_file_at("/w/a/test/T.java", "import module a;", Language::Java);
    db.add_file_at(
        "/w/kit/module-info.java",
        "module kit { exports kit; }",
        Language::Java,
    );
    db.add_file_at(
        "/w/b/module-info.java",
        "module b { requires a; }",
        Language::Java,
    );
    let (_, dependent) = db.add_file_at("/w/b/B.java", "import module a;", Language::Java);
    db.seal_workspace();
    let id = |name: &str| vlie_salsa::CompilationId {
        module: SmolStr::new(":a"),
        name: SmolStr::new(name),
    };
    let by_file = BTreeMap::from([
        (main, id("main")),
        (test, id("test")),
        (test_use, id("test")),
    ]);
    let compilations = BTreeMap::from([
        (id("main"), vlie_salsa::Compilation::default()),
        (id("test"), vlie_salsa::Compilation::default()),
    ]);
    let table = vlie_salsa::FileCompilations::builder(by_file, compilations)
        .tests(BTreeSet::from([id("test")]))
        .new(db.db());
    db.db_mut().set_file_compilations(table);

    let packages = |from| {
        module_import_packages(db.db(), from, "a")
            .expect("module a resolves")
            .to_vec()
    };
    assert_eq!(packages(dependent), ["a.api"]);
    assert_eq!(packages(test_use), ["a.testkit", "kit"]);
}

/// REQ-2856: a source its placement puts into a module reads the module
/// through its own compilation's descriptor of it, and one whose
/// compilation holds none through the main descriptors.
#[test]
fn a_placed_source_imports_through_its_own_compilations_descriptor() {
    let mut db = TestDb::new();
    let mut by_file = BTreeMap::new();
    let mut add = |path: &str, text: &str, compilation: &str| {
        let (_, file) = db.add_file_at(path, text, Language::Java);
        let id = vlie_salsa::CompilationId {
            module: SmolStr::new(":a"),
            name: SmolStr::new(compilation),
        };
        by_file.insert(file, id);
        file
    };
    const MAIN: &str = "module a { exports a.api; }";
    const TEST: &str = "module a { exports a.testkit; }";
    const USE: &str = "import module a;";
    add("/w/a/main/module-info.java", MAIN, "main");
    add("/w/a/test/module-info.java", TEST, "test");
    let own = add("/w/a/test/T.java", USE, "test");
    let elsewhere = add("/w/a/generated/G.java", USE, "test");
    let bare = add("/w/a/it/I.java", USE, "integrationTest");
    db.seal_workspace();
    let ids: BTreeSet<_> = by_file.values().cloned().collect();
    let tests = ids.iter().filter(|id| id.name == "test").cloned().collect();
    let compilations = ids
        .into_iter()
        .map(|id| (id, vlie_salsa::Compilation::default()))
        .collect();
    let table = vlie_salsa::FileCompilations::builder(by_file, compilations)
        .tests(tests)
        .new(db.db());
    db.db_mut().set_file_compilations(table);
    let patch = vlie_salsa::ModulePlacement::Patch {
        name: SmolStr::new("a"),
    };
    let placed = [own, elsewhere, bare].map(|file| (file, patch.clone()));
    let placements = vlie_salsa::ModulePlacements::new(db.db(), BTreeMap::from(placed));
    db.db_mut().set_module_placements(placements);

    let packages = |from| {
        module_import_packages(db.db(), from, "a")
            .expect("module a resolves")
            .to_vec()
    };
    assert_eq!(packages(own), ["a.testkit"]);
    assert_eq!(packages(elsewhere), ["a.testkit"]);
    assert_eq!(packages(bare), ["a.api"]);
}

#[test]
fn package_info_file_does_not_leak_across_compilations() {
    let mut db = TestDb::new();
    let mut by_file = BTreeMap::new();
    let mut add = |path: &str, text: &str, module: &str| {
        let (_, file) = db.add_file_at(path, text, Language::Java);
        let id = vlie_salsa::CompilationId {
            module: SmolStr::new(module),
            name: SmolStr::new("main"),
        };
        by_file.insert(file, id);
        file
    };
    let marked_pkg_info = add(
        "/w/mod_a/pkg/package-info.java",
        "@org.jspecify.annotations.NullMarked\npackage pkg;\n",
        ":a",
    );
    let marked_cls = add(
        "/w/mod_a/pkg/Marked.java",
        "package pkg; class Marked {}",
        ":a",
    );
    let unmarked_cls = add(
        "/w/mod_b/pkg/Unmarked.java",
        "package pkg; class Unmarked {}",
        ":b",
    );
    db.seal_workspace();
    let compilations = by_file
        .values()
        .cloned()
        .map(|id| (id, vlie_salsa::Compilation::default()))
        .collect();
    let table = vlie_salsa::FileCompilations::builder(by_file, compilations).new(db.db());
    db.db_mut().set_file_compilations(table);

    assert_eq!(
        package_info_file(db.db(), marked_cls, "pkg"),
        Some(marked_pkg_info)
    );
    assert_eq!(package_info_file(db.db(), unmarked_cls, "pkg"), None);
}

#[test]
fn source_path_package_info_is_excluded() {
    let mut db = TestDb::new();
    let (_, sp_pkg_info) = db.add_file_at(
        "/w/sp/pkg/package-info.java",
        "@org.jspecify.annotations.NullMarked\npackage pkg;\n",
        Language::Java,
    );
    let (_, use_file) = db.add_file_at(
        "/w/app/pkg/Use.java",
        "package pkg; class Use {}",
        Language::Java,
    );
    let (_, root_mod) = db.add_file_at(
        "module-info.java",
        "module root.mod { exports pkg; }",
        Language::Java,
    );
    let (_, sub_mod) = db.add_file_at(
        "sub/module-info.java",
        "module sub.mod { exports sub; }",
        Language::Java,
    );
    let (_, root_rel) = db.add_file_at(
        "pkg/Root.java",
        "package pkg; class Root {}",
        Language::Java,
    );
    let (_, sub_rel) = db.add_file_at("sub/Sub.java", "package sub; class Sub {}", Language::Java);
    db.seal_workspace();

    let source_paths = vlie_salsa::SourcePaths::new(
        db.db(),
        BTreeMap::new(),
        None,
        BTreeSet::from([sp_pkg_info]),
    );
    db.db_mut().set_source_paths(source_paths);

    assert_eq!(package_info_file(db.db(), use_file, "pkg"), None);
    assert_eq!(owning_module_info_file(db.db(), root_rel), Some(root_mod));
    assert_eq!(owning_module_info_file(db.db(), sub_rel), Some(sub_mod));
    assert_eq!(owning_module_info_file(db.db(), use_file), None);
}

mod archive_views {
    use std::sync::Arc;
    use vlie_declaration_visibility::{ClassViewKey, archives_in, class_view};
    use vlie_test_mocks::TestDb;

    #[test]
    fn class_views_select_the_multi_release_entry_per_compilation() {
        use std::collections::BTreeMap;

        use vlie_salsa::{Compilation, CompilationId, FileCompilations, JarEntry};

        let mut fixture = TestDb::new();
        let db = fixture.db();
        let path = std::path::PathBuf::from("socket.jar");
        let jars = [8, 17].map(|r| JarEntry::at_release(path.clone(), [0; 16], r));
        let classpath = vlie_salsa::ClasspathInput::new(db, Arc::from(jars));
        let ids = ["test", "main"].map(|name| CompilationId {
            module: "m".into(),
            name: name.into(),
        });
        let table = ids
            .iter()
            .map(|id| {
                (
                    id.clone(),
                    Compilation {
                        archives: Some(Arc::from([path.clone()])),
                        depends_on: Vec::new(),
                        platform: None,
                        patches: Arc::default(),
                        ..Compilation::default()
                    },
                )
            })
            .collect();
        let compilations = FileCompilations::builder(BTreeMap::new(), table)
            .jar_releases(BTreeMap::from([(ids[0].clone(), 8), (ids[1].clone(), 17)]))
            .new(db);
        fixture.db_mut().set_file_compilations(compilations);
        fixture.db_mut().set_classpath(classpath);
        let db = fixture.db();
        let views = ids
            .each_ref()
            .map(|id| class_view(db, ClassViewKey::of_compilation(db, id.clone())).unwrap());
        for (index, id) in ids.iter().enumerate() {
            let key = ClassViewKey::of_compilation(db, id.clone());
            assert_eq!(archives_in(db, key), [index as u32]);
            assert!(!views[index].hides(index as u32));
            assert!(views[index].hides((1 - index) as u32));
        }
        use salsa::Setter as _;
        compilations
            .set_jar_releases(fixture.db_mut())
            .to(BTreeMap::from([(ids[0].clone(), 17), (ids[1].clone(), 17)]));
        let db = fixture.db();
        for id in &ids {
            let key = ClassViewKey::of_compilation(db, id.clone());
            assert_eq!(class_view(db, key).unwrap(), views[1]);
            assert_eq!(archives_in(db, key), [1]);
        }
    }

    #[test]
    fn equal_classpaths_share_storage_and_keep_patch_precedence() {
        use std::collections::BTreeMap;
        use vlie_salsa::{Compilation, CompilationId, FileCompilations, JarEntry};

        let mut fixture = TestDb::new();
        let db = fixture.db();
        let jars = ["a.jar", "b.jar", "patch.jar", "second-patch.jar"]
            .map(|p| JarEntry::new(p.into(), [0; 16]));
        let classpath = vlie_salsa::ClasspathInput::new(db, Arc::from(jars));
        let id = |module: &str| CompilationId {
            module: module.into(),
            name: "main".into(),
        };
        let plain = Compilation {
            archives: Some(Arc::from(["b.jar".into(), "a.jar".into()])),
            depends_on: Vec::new(),
            patches: Default::default(),
            platform: None,
            ..Compilation::default()
        };
        let patched = Compilation {
            patches: Arc::from(["patch.jar", "second-patch.jar", "patch.jar"].map(|path| {
                vlie_salsa::PatchArchive {
                    module: "java.base".into(),
                    path: path.into(),
                }
            })),
            ..plain.clone()
        };
        let input = FileCompilations::new(
            db,
            BTreeMap::new(),
            BTreeMap::from([
                (id("one"), plain.clone()),
                (id("two"), plain),
                (id("three"), patched),
            ]),
        );
        fixture.db_mut().set_file_compilations(input);
        fixture.db_mut().set_classpath(classpath);
        let db = fixture.db();
        let key = |module| ClassViewKey::of_compilation(db, id(module));
        let view = |module| class_view(db, key(module)).unwrap();
        assert!(Arc::ptr_eq(&view("one"), &view("two")));
        assert!(view("one").hides(2));
        assert!(!view("three").hides(2));
        assert_eq!(archives_in(db, key("three")), [2, 3, 1, 0]);
        assert_eq!(archives_in(db, key("one")), [1, 0]);
    }
}

mod source_path {
    use smol_str::SmolStr;
    use std::collections::{BTreeMap, BTreeSet};
    use vlie_core::Language;
    use vlie_declaration_visibility::compilation_id_distance;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, SourcePaths};
    use vlie_test_mocks::TestDb;

    fn first(entries: &[&str], path: &str) -> Option<usize> {
        let mut fixture = TestDb::new();
        let (_, file) = fixture.add_file_at(path, "class C {}", Language::Java);
        fixture.seal_workspace();
        let db = fixture.db();
        let compilation = CompilationId {
            module: "m".into(),
            name: "main".into(),
        };
        let sources = SourcePaths::new(
            db,
            BTreeMap::from([(
                compilation.module.clone(),
                entries.iter().map(SmolStr::new).collect(),
            )]),
            None,
            BTreeSet::from([file]),
        );
        let compilations = FileCompilations::new(
            db,
            BTreeMap::new(),
            BTreeMap::from([(compilation.clone(), Compilation::default())]),
        );
        fixture.db_mut().set_source_paths(sources);
        compilation_id_distance(fixture.db(), compilations, &compilation, file)
            .map(|rank| usize::try_from(rank - u32::MAX / 2).unwrap())
    }

    #[test]
    fn a_file_ranks_by_the_first_entry_whose_directory_holds_it() {
        assert_eq!(first(&["a", "b"], "b/p/C.java"), Some(1));
        assert_eq!(first(&["b", "b/p"], "b/p/C.java"), Some(0));
        assert_eq!(first(&["src"], "src2/p/C.java"), None);
        assert_eq!(first(&[""], "p/C.java"), Some(0));
        assert_eq!(first(&[], "p/C.java"), None);
    }

    #[test]
    fn entry_of_handles_trailing_slash() {
        assert_eq!(first(&["src/"], "src/p/C.java"), Some(0));
        assert_eq!(first(&["src/"], "src2/p/C.java"), None);
        assert_eq!(first(&["/"], "/p/C.java"), Some(0));
        assert_eq!(first(&["/"], "p/C.java"), None);
        assert_eq!(first(&["a/", "b/"], "b/p/C.java"), Some(1));
        assert_eq!(first(&["/w/src///"], "/w/src/A.java"), Some(0));
    }
}
