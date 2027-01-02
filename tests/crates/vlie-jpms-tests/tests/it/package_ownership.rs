// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The module a class or a package belongs to as one file reads it, and
//! whether a module sees a package (JLS 7.4.3).

use std::sync::Arc;

use vlie_declaration_index::resolve_type_id_from;
use vlie_jpms::{module_holds_class, package_visible_to};
use vlie_salsa::{Compilation, DeclOrigin, FileId, FqName, ModulePlacement, PatchArchive, TypeId};

use crate::archives::{Archives, ClassFile, ModuleInfo};
use crate::graphs::{compile, file_id};
use crate::project::Project;

const FROM: &str = "a/pa/A.java";

fn four_modules() -> Project {
    Project::new(&[
        ("a/module-info.java", "module a { requires b; }\n"),
        (FROM, "package pa;\npublic class A {}\n"),
        (
            "b/module-info.java",
            "module b { requires transitive c; requires d; exports pb;\n\
             exports pb.to.a to x, a; exports pb.to.x to x; }\n",
        ),
        ("b/pb/B.java", "package pb;\npublic class B {}\n"),
        ("b/pb/to/a/T.java", "package pb.to.a;\npublic class T {}\n"),
        ("b/pb/to/x/T.java", "package pb.to.x;\npublic class T {}\n"),
        ("b/hidden/H.java", "package hidden;\npublic class H {}\n"),
        ("c/module-info.java", "module c { exports pc; }\n"),
        ("c/pc/C.java", "package pc;\npublic class C {}\n"),
        (
            "d/module-info.java",
            "module d { exports pd; exports split; }\n",
        ),
        ("d/pd/D.java", "package pd;\npublic class D {}\n"),
        ("d/split/D.java", "package split;\npublic class D {}\n"),
        ("c/split/C.java", "package split;\npublic class C {}\n"),
    ])
}

#[track_caller]
fn assert_sees(project: &Project, cases: &[(&str, &str, bool)], case: &str) {
    for (from, package, expected) in cases {
        assert_eq!(
            package_visible_to(project.db.db(), project.file(FROM), from, package),
            *expected,
            "{case}: {from} sees {package}"
        );
    }
}

/// A module sees its own packages and those a module it reads exports to
/// it: unqualified, or naming it.
#[test]
fn a_module_sees_what_the_modules_it_reads_export_to_it() {
    let project = four_modules().with_archives(Archives::new().standard_jdk());
    assert_sees(
        &project,
        &[
            ("a", "pa", true),
            ("a", "pb", true),
            ("a", "pb.to.a", true),
            ("a", "pb.to.x", false),
            ("a", "pb.to", false),
            ("a", "hidden", false),
            ("a", "pc", true),
            ("a", "pd", false),
            ("a", "split", false),
            ("a", "java.util", true),
            ("a", "jdk.internal.misc", false),
            ("a", "java.sql", false),
            ("a", "nowhere", false),
            ("b", "hidden", true),
            ("b", "pa", false),
            ("b", "pd", true),
            ("b", "split", true),
            ("c", "pb", false),
            ("java.sql", "java.util.logging", true),
            ("java.sql", "jdk.internal.misc", true),
            ("java.logging", "jdk.internal.misc", false),
        ],
        "directives",
    );
    let project = project.javac(&[
        "--add-reads",
        "a=d",
        "--add-exports",
        "b/hidden=a",
        "--add-exports",
        "b/pb.to.x=ALL-UNNAMED",
        "--add-exports",
        "java.base/jdk.internal.misc=x,a",
    ]);
    assert_sees(
        &project,
        &[
            ("a", "pd", true),
            ("a", "split", true),
            ("a", "hidden", true),
            ("a", "pb.to.x", false),
            ("a", "jdk.internal.misc", true),
            ("c", "hidden", false),
            ("c", "pd", false),
        ],
        "options",
    );
}

/// REQ-9784: a module nothing describes, and any module while no JDK is
/// read, sees every package, which keeps the rules over it silent.
#[test]
fn a_missing_descriptor_hides_no_package() {
    let project = four_modules();
    assert_sees(
        &project,
        &[
            ("a", "hidden", true),
            ("a", "java.sql", true),
            ("x", "pa", true),
        ],
        "no JDK",
    );
    let project = project.with_archives(Archives::new().standard_jdk());
    assert_sees(
        &project,
        &[
            ("a", "hidden", false),
            ("x", "pa", true),
            ("x", "hidden", true),
        ],
        "no descriptor of x",
    );
}

fn lib(exports: &'static [(&'static str, &'static [&'static str])]) -> ModuleInfo<'static> {
    ModuleInfo {
        name: "lib",
        requires: &[("java.base", false)],
        exports,
        ..ModuleInfo::default()
    }
}

/// A module path module holds the packages its archive does, exports those
/// its descriptor says, and an automatic one every package it holds. Of two
/// archives of a name only the first counts.
#[test]
fn a_module_path_module_holds_the_packages_of_its_archive() {
    let archives = Archives::new()
        .standard_jdk()
        .jar(
            "1-lib.jar",
            Some(lib(&[("lib.api", &[])])),
            &[
                ClassFile::class("lib/api/L"),
                ClassFile::class("lib/internal/I"),
            ],
        )
        .jar(
            "2-lib.jar",
            Some(lib(&[("lib.late", &[])])),
            &[ClassFile::class("lib/late/L")],
        )
        .jar("auto.jar", None, &[ClassFile::class("auto/inner/A")]);
    let project = Project::new(&[
        (
            "a/module-info.java",
            "module a { requires lib; requires auto; }\n",
        ),
        (FROM, "package pa;\npublic class A {}\n"),
    ])
    .with_archives(archives)
    .javac(&["-p", "{lib}/1-lib.jar:{lib}/2-lib.jar:{lib}/auto.jar"]);
    assert_sees(
        &project,
        &[
            ("a", "lib.api", true),
            ("a", "lib.internal", false),
            ("a", "lib.late", false),
            ("a", "auto.inner", true),
            ("a", "auto", false),
            ("lib", "lib.internal", true),
            ("lib", "lib.late", false),
            ("lib", "auto.inner", false),
            ("lib", "pa", false),
        ],
        "module path",
    );
}

/// The library class `package.name`.
fn library<'db>(project: &'db Project, package: &str, name: &str) -> TypeId<'db> {
    let fqn = FqName::from_segments(package, &[name]);
    TypeId::new(project.db.db(), DeclOrigin::Bytecode, fqn)
}

/// The modules of `names` that hold `class`, as the file at `path` reads it.
fn holders(project: &Project, path: &str, names: &[&str], class: TypeId<'_>) -> Vec<String> {
    let db = project.db.db();
    names
        .iter()
        .filter(|name| module_holds_class(db, project.file(path), name, class))
        .map(ToString::to_string)
        .collect()
}

/// A class is its source's module's, its module path archive's or the JDK
/// module's of its package; a class of the class path, and one nothing
/// places, is no named module's.
#[test]
fn a_class_belongs_to_the_module_that_declares_or_ships_it() {
    let archives = Archives::new()
        .standard_jdk()
        .jar("lib.jar", Some(lib(&[])), &[ClassFile::class("lib/L")])
        .jar("auto.jar", None, &[ClassFile::class("auto/A")])
        .jar("cp.jar", Some(lib(&[])), &[ClassFile::class("cp/C")]);
    let project = Project::new(&[
        ("a/module-info.java", "module a {}\n"),
        (FROM, "package pa;\npublic class A {}\n"),
        ("loose/pl/L.java", "package pl;\npublic class L {}\n"),
        (
            "patch/java/sql/P.java",
            "package java.sql;\npublic class P {}\n",
        ),
        ("patch/gone/G.java", "package gone;\npublic class G {}\n"),
    ])
    .with_archives(archives)
    .javac(&["-p", "{lib}/lib.jar:{lib}/auto.jar"])
    .placed(vec![
        (
            "patch/java/sql/P.java",
            ModulePlacement::Patch {
                name: "java.sql".into(),
            },
        ),
        (
            "patch/gone/G.java",
            ModulePlacement::Patch {
                name: "gone".into(),
            },
        ),
    ]);
    let names = ["a", "lib", "auto", "java.base", "java.sql", "gone"];
    let source = |path: &str, package: &str, name: &str| {
        let file = file_id(&project, path);
        resolve_type_id_from(project.db.db(), file, package, name).unwrap()
    };
    let none: [&str; 0] = [];
    let of = |class| holders(&project, FROM, &names, class);
    assert_eq!(of(source(FROM, "pa", "A")), ["a"]);
    assert_eq!(of(source("loose/pl/L.java", "pl", "L")), none);
    assert_eq!(
        of(source("patch/java/sql/P.java", "java.sql", "P")),
        ["java.sql"]
    );
    assert_eq!(
        of(source("patch/gone/G.java", "gone", "G")),
        none,
        "no descriptor of `gone`"
    );
    assert_eq!(of(library(&project, "lib", "L")), ["lib"]);
    assert_eq!(of(library(&project, "auto", "A")), ["auto"]);
    assert_eq!(
        of(library(&project, "cp", "C")),
        none,
        "a class path archive"
    );
    assert_eq!(of(library(&project, "java.util", "List")), ["java.base"]);
    assert_eq!(of(library(&project, "java.sql", "Driver")), ["java.sql"]);
    assert_eq!(of(library(&project, "java.sql", "Absent")), none);
    let db = project.db.db();
    let deleted = DeclOrigin::Source(FileId::new(99));
    let deleted = TypeId::new(db, deleted, FqName::from_segments("pa", &["Gone"]));
    assert_eq!(of(deleted), none, "a class of a file the workspace lost");
    let error = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("pa", &["A"]));
    assert_eq!(of(error), none);
}

/// The compilation patches `archive` into `module`.
fn patching(archives: &Archives, patches: &[(&str, &str)]) -> Compilation {
    let patches: Vec<_> = patches
        .iter()
        .map(|(module, archive)| PatchArchive {
            module: (*module).into(),
            path: archives.path(archive),
        })
        .collect();
    Compilation {
        patches: Arc::from(patches),
        ..Compilation::default()
    }
}

/// `--patch-module` puts an archive's classes, also those of a package only
/// it holds, into the patched module, for the compilation that gives it
/// alone, and before the module path's own name for the archive.
#[test]
fn a_patch_archives_classes_are_the_patched_modules() {
    let archives = Archives::new()
        .standard_jdk()
        .jar(
            "extra.jar",
            None,
            &[
                ClassFile::class("java/sql/Extra"),
                ClassFile::class("added/N"),
            ],
        )
        .jar("other.jar", None, &[ClassFile::class("other/O")]);
    let table = [
        (":p/main", patching(&archives, &[("java.sql", "extra.jar")])),
        (
            ":ghost/main",
            patching(&archives, &[("ghost", "extra.jar")]),
        ),
        (
            ":gone/main",
            patching(&archives, &[("java.sql", "absent.jar")]),
        ),
        (":plain/main", Compilation::default()),
    ];
    let files = [
        ("p/P.java", ":p/main"),
        ("ghost/G.java", ":ghost/main"),
        ("gone/G.java", ":gone/main"),
        ("plain/P.java", ":plain/main"),
        ("omitted/O.java", ":omitted/main"),
    ];
    let mut project = Project::new(&files.map(|(path, _)| (path, "class X {}\n")))
        .with_archives(archives)
        .javac(&["-p", "{lib}/extra.jar:{lib}/other.jar"]);
    compile(&mut project, &files, &table, &[]);
    let names = ["java.sql", "extra", "ghost", "other"];
    let holding = |path: &str, package: &str, name: &str| {
        let class = library(&project, package, name);
        holders(&project, path, &names, class)
    };
    let none: [&str; 0] = [];
    for (path, expected) in [
        ("p/P.java", &["java.sql"][..]),
        ("ghost/G.java", &none[..]),
        ("gone/G.java", &none[..]),
        ("plain/P.java", &none[..]),
        // The model names `:omitted/main` and doesn't describe it, so it
        // reads every archive.
        ("omitted/O.java", &["extra"]),
    ] {
        assert_eq!(holding(path, "added", "N"), expected, "{path}");
        assert_eq!(holding(path, "java.sql", "Extra"), expected, "{path}");
        assert_eq!(holding(path, "other", "O"), ["other"], "{path}");
        let db = project.db.db();
        let file = project.file(path);
        assert_eq!(
            package_visible_to(db, file, "java.sql", "added"),
            path == "p/P.java",
            "{path}: java.sql holds `added`"
        );
        assert!(!package_visible_to(db, file, "java.sql", "add"), "{path}");
    }
}

/// A compilation that doesn't read an archive sees no class of it.
#[test]
fn a_class_the_compilation_hides_has_no_module() {
    let archives =
        Archives::new()
            .standard_jdk()
            .jar("lib.jar", Some(lib(&[])), &[ClassFile::class("lib/L")]);
    let without = Compilation {
        archives: Some(Arc::default()),
        ..Compilation::default()
    };
    let mut project = Project::new(&[("x/X.java", "class X {}\n"), ("y/Y.java", "class Y {}\n")])
        .with_archives(archives)
        .javac(&["-p", "{lib}/lib.jar"]);
    compile(
        &mut project,
        &[("x/X.java", ":x/main")],
        &[(":x/main", without)],
        &[],
    );
    let class = library(&project, "lib", "L");
    assert!(holders(&project, "x/X.java", &["lib"], class).is_empty());
    assert_eq!(holders(&project, "y/Y.java", &["lib"], class), ["lib"]);
}
