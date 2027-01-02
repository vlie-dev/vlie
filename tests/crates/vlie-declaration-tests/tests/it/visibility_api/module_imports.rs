// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The packages `import module` brings in from the workspace's descriptors
//! (JLS 7.5.5).

use std::collections::BTreeSet;

use vlie_declaration_visibility::{module_import_packages, owning_module_info_file};
use vlie_salsa::{DefaultBuild, FileId, JavacOptions};

use super::{World, add_exports, id, imported};

/// Adds the descriptor of each `(directory, body)`.
fn describe<const N: usize>(world: &mut World, modules: [(&str, &str); N]) -> [FileId; N] {
    modules.map(|(dir, text)| world.add("", &format!("{dir}/module-info.java"), text))
}

/// Only an import that names a module of the workspace finds one, and a
/// module that exports nothing imports nothing.
#[test]
fn an_import_needs_a_module_of_its_name() {
    let mut world = World::default();
    describe(&mut world, [("lib", "module my.lib { }")]);
    let file = world.add("", "app/U.java", "class U {}");
    let missing = FileId::new(50);
    assert_eq!(
        module_import_packages(world.db.db(), file, "my.lib"),
        None,
        "no workspace yet"
    );
    let db = world.seal();
    assert_eq!(imported(db, file, "my.lib"), Some(Vec::new()));
    assert_eq!(imported(db, file, "my"), None);
    assert_eq!(imported(db, file, ""), None);
    assert_eq!(imported(db, missing, "my.lib"), None);
}

/// Only `requires transitive` is followed, nearest module first, each module
/// and each package once, and past a module nobody declares.
#[test]
fn transitive_requires_are_followed_breadth_first() {
    let mut world = World::default();
    describe(
        &mut world,
        [
            (
                "top",
                "module top { requires transitive left; requires transitive gone; \
                 requires transitive right; requires plain; requires static fixed; \
                 exports top.api; exports shared; }",
            ),
            (
                "left",
                "module left { requires transitive deep; exports left.api; exports shared; }",
            ),
            (
                "right",
                "module right { requires transitive deep; requires static transitive fixed; \
                 exports right.api; }",
            ),
            (
                "deep",
                "module deep { requires transitive top; exports deep.api; }",
            ),
            ("plain", "module plain { exports plain.api; }"),
            ("fixed", "module fixed { exports fixed.api; }"),
        ],
    );
    let file = world.add("", "app/U.java", "class U {}");
    let db = world.seal();
    let packages = imported(db, file, "top").unwrap();
    assert_eq!(
        packages,
        [
            "top.api",
            "shared",
            "left.api",
            "right.api",
            "deep.api",
            "fixed.api"
        ]
    );
}

/// A qualified export reaches the modules it names, and `--add-exports`
/// opens a package of a module the import reaches to its targets.
#[test]
fn exports_reach_the_modules_they_name() {
    let mut world = World::default();
    describe(
        &mut world,
        [
            (
                "lib",
                "module lib { requires transitive base; exports lib.api; \
                 exports lib.friends to app, tool; exports lib.app to app; }",
            ),
            ("base", "module base { exports base.tool to tool; }"),
            ("apart", "module apart { exports apart.api; }"),
            ("app", "module app { requires lib; }"),
            ("tool", "module tool { requires lib; }"),
        ],
    );
    let [app, tool, bare] =
        ["app", "tool", "bare"].map(|dir| world.add("", &format!("{dir}/U.java"), "class U {}"));
    world.options(JavacOptions {
        add_exports: vec![
            add_exports("base", "base.added", &["app", "ALL-UNNAMED"]),
            add_exports("lib", "lib.api", &["app"]),
            add_exports("lib", "lib.added", &["tool"]),
            add_exports("apart", "apart.added", &["app"]),
        ],
        ..JavacOptions::default()
    });
    let db = world.seal();
    for (file, expected) in [
        (
            app,
            &["lib.api", "lib.friends", "lib.app", "base.added"][..],
        ),
        (tool, &["lib.api", "lib.friends", "lib.added", "base.tool"]),
        (bare, &["lib.api", "base.added"]),
    ] {
        assert_eq!(imported(db, file, "lib").unwrap(), expected);
    }
}

/// A module declared by test compilations alone is read through their
/// descriptors, and by any other through each main descriptor.
#[test]
fn a_module_is_read_through_its_main_descriptors() {
    let mut world = World::default();
    for name in ["m/main", "m/extra", "m/test", "m/it", "u/main"] {
        world.compile(name, &[]);
    }
    world.tests = BTreeSet::from([id("m/test"), id("m/it")]);
    for (owner, dir, text) in [
        ("m/main", "main", "module lib { exports main.api; }"),
        ("m/extra", "extra", "module lib { exports extra.api; }"),
        ("m/test", "test", "module lib { exports test.api; }"),
        ("m/test", "kit", "module kit { exports kit.test; }"),
        ("m/it", "it", "module kit { exports kit.it; }"),
    ] {
        world.add(owner, &format!("{dir}/module-info.java"), text);
    }
    let file = world.file("u/main");
    let db = world.seal();
    assert_eq!(
        imported(db, file, "lib").unwrap(),
        ["main.api", "extra.api"]
    );
    assert_eq!(imported(db, file, "kit").unwrap(), ["kit.test", "kit.it"]);
}

/// A descriptor counts when the build compiles it: not one on a source path,
/// one outside the default build or a file that only looks like one.
#[test]
fn only_compiled_descriptors_declare_modules() {
    let mut world = World::default();
    let [_, on_path, unbuilt] = describe(
        &mut world,
        [
            ("built", "module built { exports built.api; }"),
            ("path", "module path { exports path.api; }"),
            ("unbuilt", "module unbuilt { exports unbuilt.api; }"),
        ],
    );
    let kotlin = vlie_salsa::Language::Kotlin;
    let text = "module kotlin { exports k.api; }";
    world.db.add_file_at("k/module-info.java", text, kotlin);
    world.add(
        "",
        "x/not-module-info.java",
        "module near { exports n.api; }",
    );
    world.add("", "x/Code.java", "module code { exports c.api; }");
    let users = ["built", "path", "unbuilt"]
        .map(|dir| world.add("", &format!("{dir}/U.java"), "class U {}"));
    world.source_paths(&[], &[on_path]);
    let build = DefaultBuild::new(world.db.db(), BTreeSet::from([unbuilt]));
    world.db.set_default_build(build);
    let db = world.seal();
    assert_eq!(imported(db, users[0], "built").unwrap(), ["built.api"]);
    for module in ["path", "unbuilt", "kotlin", "near", "code"] {
        assert_eq!(imported(db, users[0], module), None, "{module}");
    }
    assert!(owning_module_info_file(db, users[0]).is_some());
    assert_eq!(owning_module_info_file(db, users[1]), None);
    assert_eq!(owning_module_info_file(db, users[2]), None);
}

/// An unfinished descriptor declares no nameless module and exports no
/// nameless package.
#[test]
fn an_unfinished_descriptor_names_nothing() {
    let mut world = World::default();
    let [nameless, _] = describe(
        &mut world,
        [
            ("bare", "module { exports bare.api; }"),
            (
                "lib",
                "module lib { exports ; exports lib.api; requires transitive ; }",
            ),
        ],
    );
    let file = world.add("", "bare/U.java", "class U {}");
    let db = world.seal();
    assert_eq!(imported(db, file, ""), None);
    assert_eq!(imported(db, file, "lib").unwrap(), ["lib.api"]);
    assert_ne!(owning_module_info_file(db, file), Some(nameless));
}
