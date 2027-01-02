// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which descriptor and which `package-info.java` a source file is compiled
//! against.

use std::collections::BTreeSet;

use vlie_declaration_visibility::{owning_module_info_file, package_info_file};
use vlie_salsa::{DefaultBuild, FileId, ModulePlacement, ModulePlacements};

use super::{World, id, imported};

fn place(world: &mut World, files: &[(FileId, ModulePlacement)]) {
    let placements = ModulePlacements::new(world.db.db(), files.iter().cloned().collect());
    world.db.set_module_placements(placements);
}

fn patch(name: &str) -> ModulePlacement {
    ModulePlacement::Patch { name: name.into() }
}

/// A file no compilation claims is in the module of the nearest descriptor
/// above it, by whole directories.
#[test]
fn the_nearest_directory_owns_an_unclaimed_file() {
    let cases: &[(&[&str], &str, Option<usize>)] = &[
        (&["a", "a/inner"], "a/inner/p/U.java", Some(1)),
        (&["a/inner", "a"], "a/other/U.java", Some(1)),
        (&["a"], "ab/U.java", None),
        (&["a"], "a.java", None),
        (&["a/inner"], "a/U.java", None),
        // The relative root holds relative paths, and `/` absolute ones.
        (&[""], "p/U.java", Some(0)),
        (&[""], "/p/U.java", None),
        (&["/"], "/p/U.java", Some(0)),
        (&["/"], "p/U.java", None),
        (&["/", "/w"], "/w/U.java", Some(1)),
        (&["/w"], "/w2/U.java", None),
        // A file without a path lies in no directory.
        (&[""], "", None),
    ];
    for (roots, path, expected) in cases {
        let mut world = World::default();
        let descriptors: Vec<FileId> = roots
            .iter()
            .map(|root| {
                let dir = match *root {
                    "" | "/" => (*root).to_owned(),
                    dir => format!("{dir}/"),
                };
                world.add("", &format!("{dir}module-info.java"), "module m {}")
            })
            .collect();
        let file = world.add("", path, "class U {}");
        let db = world.seal();
        assert_eq!(
            owning_module_info_file(db, file),
            expected.map(|at| descriptors[at]),
            "{path} below {roots:?}"
        );
    }
}

/// The descriptor a compilation holds owns its files wherever they lie
/// (REQ-2858). A file the model leaves out reads the main view of a
/// descriptor two compilations compile.
#[test]
fn a_compilations_descriptor_owns_its_files() {
    let mut world = World::default();
    for name in ["m/test", "m/main", "m/plain"] {
        world.compile(name, &[]);
    }
    world.tests = BTreeSet::from([id("m/test")]);
    let text = "module m { exports m.api; }";
    let test = world.add("m/test", "src/module-info.java", text);
    let main = world.add("m/main", "src/module-info.java", text);
    let nearer = world.add("", "src/gen/module-info.java", "module near {}");
    let generated = world.add("m/main", "src/gen/G.java", "class G {}");
    let tested = world.add("m/test", "elsewhere/T.java", "class T {}");
    let plain = world.add("m/plain", "src/gen/P.java", "class P {}");
    let left_out = world.add("m", "src/L.java", "class L {}");
    let outside = world.add("m/plain", "elsewhere/P.java", "class P {}");
    let db = world.seal();
    for (file, expected) in [
        (generated, Some(main)),
        (tested, Some(test)),
        // Its compilation holds no descriptor, so the directory decides.
        (plain, Some(nearer)),
        (left_out, Some(main)),
        (outside, None),
    ] {
        assert_eq!(owning_module_info_file(db, file), expected, "{file:?}");
    }
}

/// A placement names the module whatever the directory says. The descriptor
/// is that module's in the file's compilation, or the nearest one of the
/// module where the compilation isn't known.
#[test]
fn a_placement_names_the_module() {
    let mut world = World::default();
    for name in ["m/main", "m/bare"] {
        world.compile(name, &[]);
    }
    let a = world.add("m/main", "src/a/module-info.java", "module a {}");
    let b = world.add("m/main", "src/b/module-info.java", "module b {}");
    let lib = world.add(
        "",
        "lib/module-info.java",
        "module lib { exports lib.open; exports lib.b to b; exports lib.base to java.base; }",
    );
    let unplaced = world.add("m/main", "src/a/U.java", "class U {}");
    let patched = world.add("m/main", "src/a/P.java", "class P {}");
    let on_path = world.add("m/main", "src/a/S.java", "class S {}");
    let without = world.add("m/bare", "src/b/W.java", "class W {}");
    let unknown = world.add("", "src/b/K.java", "class K {}");
    let apart = world.add("", "src/a/K.java", "class K {}");
    let platform = world.add("m/main", "src/a/J.java", "class J {}");
    let source_path = ModulePlacement::SourcePath {
        name: "b".into(),
        root: "src/b".into(),
    };
    place(
        &mut world,
        &[
            (patched, patch("b")),
            (on_path, source_path),
            (without, patch("b")),
            (unknown, patch("b")),
            (apart, patch("b")),
            (platform, patch("java.base")),
        ],
    );
    let db = world.seal();
    for (name, file, descriptor, packages) in [
        ("unplaced", unplaced, Some(a), &["lib.open"][..]),
        ("patched", patched, Some(b), &["lib.open", "lib.b"]),
        (
            "on a module source path",
            on_path,
            Some(b),
            &["lib.open", "lib.b"],
        ),
        // Its compilation holds no descriptor of the module it is put into.
        ("without", without, None, &["lib.open", "lib.b"]),
        ("unknown", unknown, Some(b), &["lib.open", "lib.b"]),
        ("outside the root", apart, None, &["lib.open", "lib.b"]),
        ("platform", platform, None, &["lib.open", "lib.base"]),
    ] {
        assert_eq!(owning_module_info_file(db, file), descriptor, "{name}");
        assert_eq!(imported(db, file, "lib").unwrap(), packages, "{name}");
    }
    assert!(owning_module_info_file(db, lib) == Some(lib), "itself");
}

/// A package's `package-info.java` is the one the reader's own compilation
/// compiles, by the package it declares.
#[test]
fn a_package_info_serves_its_own_compilation() {
    let mut world = World::default();
    for name in ["m/main", "m/test"] {
        world.compile(name, &[]);
    }
    let text = "package p.q;";
    let main = world.add("m/main", "main/p/q/package-info.java", text);
    let test = world.add("m/test", "test/wrong/package-info.java", text);
    let stray = world.add("", "stray/package-info.java", text);
    let later = world.add("", "later/package-info.java", text);
    let readers = ["m/main", "m/test", "m", ""].map(|owner| world.file(owner));
    let db = world.seal();
    let found = readers.map(|reader| package_info_file(db, reader, "p.q"));
    assert_eq!(found, [Some(main), Some(test), Some(stray), Some(stray)]);
    assert_ne!(stray, later);
    for package in ["", "p", "p.q.r", "q", "wrong"] {
        assert_eq!(
            package_info_file(db, readers[0], package),
            None,
            "{package}"
        );
    }
}

/// A `package-info.java` counts by its exact name, in Java, when the build
/// compiles it and it declares a package.
#[test]
fn only_a_compiled_package_info_declares_a_package() {
    let mut world = World::default();
    let mut add = |path: &str, text: &str| world.add("", path, text);
    let root = add("package-info.java", "package root;");
    add("a/my-package-info.java", "package near;");
    add("a/package-info.java", "class NoPackage {}");
    add("b/package-info.java", "package ;");
    add("a/package-info.kt", "package kotlin.near");
    let unbuilt = add("c/package-info.java", "package unbuilt;");
    let reader = add("U.java", "class U {}");
    let kotlin = vlie_salsa::Language::Kotlin;
    let text = "package kotlin.file";
    world.db.add_file_at("k/package-info.java", text, kotlin);
    assert_eq!(
        package_info_file(world.db.db(), reader, "root"),
        None,
        "no workspace yet"
    );
    let build = DefaultBuild::new(world.db.db(), BTreeSet::from([unbuilt]));
    world.db.set_default_build(build);
    let db = world.seal();
    assert_eq!(package_info_file(db, reader, "root"), Some(root));
    for package in ["near", "", "kotlin.near", "kotlin.file", "unbuilt"] {
        assert_eq!(package_info_file(db, reader, package), None, "{package}");
    }
}
