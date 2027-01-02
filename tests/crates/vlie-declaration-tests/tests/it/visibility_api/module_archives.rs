// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Module imports that reach class path archives and the JDK's modules.

use std::path::Path;

use vlie_declaration_visibility::archive_module_named;
use vlie_salsa::{JarEntry, JavacOptions};

use super::archive_views::{plain, pooled};
use super::{World, add_exports, id, imported};

pub(super) use crate::archive_fixture::{descriptor, jar};

/// An explicit module's archive.
fn module_jar(
    dir: &Path,
    file: &str,
    name: &str,
    requires: &[&str],
    exports: &[(&str, &[&str])],
) -> JarEntry {
    let descriptor = descriptor(name, requires, exports);
    jar(dir, file, &[("module-info.class", descriptor)])
}

/// An archive of empty classes, which is a module by its file name.
fn automatic_jar(dir: &Path, file: &str, classes: &[&str]) -> JarEntry {
    let entries: Vec<_> = classes.iter().map(|class| (*class, Vec::new())).collect();
    jar(dir, file, &entries)
}

fn packages(packages: &[&str]) -> Option<Vec<String>> {
    Some(packages.iter().map(ToString::to_string).collect())
}

/// An archive's descriptor exports as a source one does: to everyone, to the
/// modules it names, and with what it requires transitively.
#[test]
fn an_explicit_archive_exports_by_its_descriptor() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let mut world = pooled([
        module_jar(
            dir,
            "lib.jar",
            "lib",
            &["+dep", "quiet"],
            &[("lib.api", &[]), ("lib.inner", &["app", "other"])],
        ),
        module_jar(dir, "dep.jar", "dep", &["+lib"], &[("dep.api", &[])]),
        module_jar(dir, "quiet.jar", "quiet", &[], &[("quiet.api", &[])]),
    ]);
    world.add("", "app/module-info.java", "module app { requires lib; }");
    let app = world.add("", "app/U.java", "class U {}");
    let unnamed = world.add("", "bare/U.java", "class U {}");
    world.options(JavacOptions {
        module_path: vec![dir.to_path_buf()],
        add_exports: vec![add_exports("lib", "lib.opened", &["ALL-UNNAMED"])],
        ..JavacOptions::default()
    });
    let db = world.seal();
    assert_eq!(
        imported(db, app, "lib"),
        packages(&["lib.api", "lib.inner", "dep.api"])
    );
    assert_eq!(
        imported(db, unnamed, "lib"),
        packages(&["lib.api", "lib.opened", "dep.api"])
    );
    assert_eq!(imported(db, unnamed, "lib.api"), None, "a package");
}

/// An automatic module exports every package it has a class in
/// (JLS 7.7.1), and none below `META-INF`.
#[test]
fn an_automatic_archive_exports_its_packages() {
    let dir = tempfile::tempdir().unwrap();
    let classes = [
        "b/deep/C.class",
        "a/A.class",
        "b/B.class",
        "b/B$In.class",
        "Root.class",
        "META-INF/versions/9/n/N.class",
    ];
    let mut world = pooled([automatic_jar(dir.path(), "tool-kit-1.2.jar", &classes)]);
    let file = world.add("", "U.java", "class U {}");
    let db = world.seal();
    assert_eq!(
        imported(db, file, "tool.kit"),
        packages(&["a", "b", "b.deep"])
    );
    assert_eq!(imported(db, file, "tool-kit-1.2"), None);
}

/// javac gives each automatic module a transitive `requires` of every other
/// automatic module, so importing one imports them all: with `auto-a.jar`
/// and `auto-b.jar` on the module path, `import module auto.a;` finds a
/// class of `auto.b`, and none of an explicit module beside them.
#[test]
fn an_automatic_module_brings_the_other_automatic_modules() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("modules");
    std::fs::create_dir(&path).unwrap();
    let pool = || {
        [
            automatic_jar(&path, "auto-a.jar", &["pa/A.class"]),
            automatic_jar(&path, "auto-b.jar", &["pb/B.class"]),
            module_jar(
                &path,
                "explicit.jar",
                "explicit",
                &["+auto.b"],
                &[("pc", &[])],
            ),
            automatic_jar(dir.path(), "auto-c.jar", &["pd/D.class"]),
        ]
    };
    for (module_path, module, expected) in [
        (vec![path.clone()], "auto.a", packages(&["pa", "pb"])),
        (vec![path.join("auto-b.jar")], "auto.a", None),
        (vec![path.clone()], "auto.b", packages(&["pb", "pa"])),
        (
            vec![path.clone()],
            "explicit",
            packages(&["pc", "pb", "pa"]),
        ),
        // On the class path alone an archive is no module to javac.
        (Vec::new(), "auto.a", None),
        (vec![path.join("explicit.jar")], "auto.a", None),
    ] {
        let mut world = pooled(pool());
        let file = world.add("", "U.java", "class U {}");
        world.options(JavacOptions {
            module_path: module_path.clone(),
            ..JavacOptions::default()
        });
        let db = world.seal();
        assert_eq!(
            imported(db, file, module),
            expected,
            "{module} on {module_path:?}"
        );
    }
    let mut world = pooled(pool());
    let file = world.add("", "U.java", "class U {}");
    let db = world.seal();
    assert_eq!(imported(db, file, "auto.a"), packages(&["pa", "pb", "pd"]));
}

#[test]
fn a_shadowed_automatic_archive_cannot_add_an_explicit_module() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for explicit_path in [false, true] {
        for source_shadow in [false, true] {
            let mut entries = vec![
                automatic_jar(dir, "dup.jar", &["automatic/Type.class"]),
                automatic_jar(dir, "root.jar", &["root/Type.class"]),
            ];
            if !source_shadow {
                entries.insert(
                    0,
                    module_jar(dir, "explicit.jar", "dup", &[], &[("explicit.api", &[])]),
                );
            }
            let mut world = pooled(entries);
            let file = world.add("", "U.java", "class U {}");
            if source_shadow {
                world.add(
                    "",
                    "dup/module-info.java",
                    "module dup { exports source.api; }",
                );
            }
            if explicit_path {
                world.options(JavacOptions {
                    module_path: if source_shadow {
                        vec![dir.join("root.jar"), dir.join("dup.jar")]
                    } else {
                        vec![
                            dir.join("explicit.jar"),
                            dir.join("dup.jar"),
                            dir.join("root.jar"),
                        ]
                    },
                    ..JavacOptions::default()
                });
            }
            let db = world.seal();
            assert_eq!(imported(db, file, "root"), packages(&["root"]));
            assert_eq!(
                imported(db, file, "dup"),
                packages(&[if source_shadow {
                    "source.api"
                } else {
                    "explicit.api"
                }])
            );
        }
    }
}

/// A module is a library `.jar` or a class directory with a descriptor. The
/// JDK's own archives are no class path modules.
#[test]
fn only_library_archives_and_class_directories_are_modules() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    for (name, bytes) in [("classes", Some("exploded")), ("empty", None)] {
        let classes = dir.join(name);
        std::fs::create_dir(&classes).unwrap();
        if let Some(module) = bytes {
            let bytes = descriptor(module, &[], &[("out.api", &[])]);
            std::fs::write(classes.join("module-info.class"), bytes).unwrap();
        }
    }
    let boot = module_jar(dir, "boot.jar", "boot", &[], &[("boot.api", &[])]);
    let entries = [
        plain(dir.join("classes").to_str().unwrap()),
        plain(dir.join("empty").to_str().unwrap()),
        plain("missing.jar"),
        JarEntry::jdk_companion(boot.path, boot.hash),
        module_jar(dir, "lib.klib", "klib", &[], &[("klib.api", &[])]),
    ];
    for explicit_path in [false, true] {
        let mut world = pooled(entries.clone());
        let file = world.add("", "U.java", "class U {}");
        if explicit_path {
            world.options(JavacOptions {
                module_path: vec![dir.to_path_buf()],
                ..JavacOptions::default()
            });
        }
        let db = world.seal();
        assert_eq!(imported(db, file, "exploded"), packages(&["out.api"]));
        for module in ["empty", "missing", "boot", "klib"] {
            assert_eq!(imported(db, file, module), None, "{module}");
            assert!(archive_module_named(db, file, module).is_none(), "{module}");
        }
    }
}

/// Of several archives of one module a compilation reads the first its class
/// path lists, and none it doesn't list.
#[test]
fn a_module_comes_from_the_readers_first_archive() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let pool = [
        module_jar(dir, "old.jar", "lib", &[], &[("old.api", &[])]),
        module_jar(dir, "new.jar", "lib", &[], &[("new.api", &[])]),
    ];
    let mut world = pooled(pool.clone());
    let mut reader = |name: &str, archives: &[usize]| {
        let archives = archives.iter().map(|at| pool[*at].path.clone()).collect();
        world.compile(name, &[]).archives = Some(archives);
        world.file(name)
    };
    let new_first = reader("m/new", &[1, 0]);
    let old_first = reader("m/old", &[0, 1]);
    let neither = reader("m/bare", &[]);
    let stray = world.file("");
    let db = world.seal();
    for (file, expected) in [
        (new_first, Some("new.api")),
        (old_first, Some("old.api")),
        (neither, None),
        (stray, Some("old.api")),
    ] {
        let found = archive_module_named(db, file, "lib").map(|module| {
            let descriptor = module.descriptor.clone().expect("an explicit module");
            descriptor.exports[0].package.to_string()
        });
        assert_eq!(found.as_deref(), expected);
        assert_eq!(
            imported(db, file, "lib"),
            expected.and_then(|package| packages(&[package]))
        );
    }
    let bare = World::default();
    assert!(archive_module_named(bare.db.db(), stray, "lib").is_none());
}

/// A module name means the workspace's own module, then an archive's, and
/// the JDK's last. A JDK descriptor is followed as any other.
#[test]
fn a_name_means_the_workspaces_module_then_an_archives_then_the_jdks() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let platform = |name: &str, requires: &[&str], package: &str| {
        let exports: [(&str, &[&str]); 2] = [(package, &[]), ("sun.inner", &["java.desktop"])];
        (
            format!("P/{name}/module-info.sig"),
            descriptor(name, requires, &exports),
        )
    };
    let descriptors = [
        platform("java.base", &[], "java.lang"),
        platform("java.sql", &["java.base", "+java.xml"], "java.sql"),
        platform("java.xml", &["java.base"], "javax.xml"),
        platform("shared", &[], "jdk.shared"),
        platform("archived", &[], "jdk.archived"),
    ];
    let entries: Vec<_> = descriptors
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.clone()))
        .collect();
    let ct_sym = jar(dir, "ct.sym", &entries);
    let mut world = pooled([
        JarEntry::at_release(ct_sym.path, ct_sym.hash, 25),
        module_jar(dir, "shared.jar", "shared", &[], &[("jar.shared", &[])]),
        module_jar(
            dir,
            "archived.jar",
            "archived",
            &[],
            &[("jar.archived", &[])],
        ),
    ]);
    world.add(
        "",
        "shared/module-info.java",
        "module shared { exports own.shared; requires transitive archived; requires transitive java.sql; }",
    );
    let file = world.add("", "bare/U.java", "class U {}");
    let db = world.seal();
    assert_eq!(
        imported(db, file, "java.sql"),
        packages(&["java.sql", "javax.xml"])
    );
    assert_eq!(imported(db, file, "archived"), packages(&["jar.archived"]));
    assert_eq!(
        imported(db, file, "shared"),
        packages(&["own.shared", "jar.archived", "java.sql", "javax.xml"])
    );
    assert_eq!(imported(db, file, "java.desktop"), None);
    assert!(archive_module_named(db, file, "java.sql").is_none());
}

/// A change to the archives or to the compilation's class path changes what
/// an import brings.
#[test]
fn an_import_follows_the_class_path() {
    use salsa::Setter as _;
    let dir = tempfile::tempdir().unwrap();
    let pool = ["one", "two"].map(|name| {
        let package = format!("{name}.api");
        let exports: [(&str, &[&str]); 1] = [(&package, &[])];
        module_jar(dir.path(), &format!("{name}.jar"), "lib", &[], &exports)
    });
    let mut world = pooled([pool[0].clone()]);
    world.compile("m/main", &[]);
    let file = world.file("m/main");
    world.seal();
    let table = world.table();
    assert_eq!(imported(world.db.db(), file, "lib"), packages(&["one.api"]));

    let classpath = vlie_salsa::Db::classpath(world.db.db()).unwrap();
    classpath
        .set_jars(world.db.db_mut())
        .to(pool.clone().into());
    assert_eq!(imported(world.db.db(), file, "lib"), packages(&["one.api"]));

    let mut compilations = world.table.clone();
    let main = compilations.get_mut(&id("m/main")).unwrap();
    main.archives = Some([pool[1].path.clone()].into());
    table.set_compilations(world.db.db_mut()).to(compilations);
    assert_eq!(imported(world.db.db(), file, "lib"), packages(&["two.api"]));
}

/// The selected module follows the module path order even when the class
/// path pool is in reverse order. A module found only on the class path
/// cannot be imported by its module name.
#[test]
fn a_module_import_follows_the_module_path_selection() {
    let dir = tempfile::tempdir().unwrap();
    let pool = [
        module_jar(dir.path(), "old.jar", "lib", &[], &[("old.api", &[])]),
        module_jar(dir.path(), "new.jar", "lib", &[], &[("new.api", &[])]),
        module_jar(dir.path(), "only.jar", "only", &[], &[("only.api", &[])]),
    ];
    for (path, expected) in [
        (
            vec![pool[1].path.clone(), pool[0].path.clone()],
            Some("new.api"),
        ),
        (
            vec![pool[0].path.clone(), pool[1].path.clone()],
            Some("old.api"),
        ),
        (vec![dir.path().join("missing.jar")], None),
        (vec![], None),
    ] {
        let mut world = pooled(pool.clone());
        let file = world.file("m/main");
        world.options(JavacOptions {
            module_path: path,
            ..JavacOptions::default()
        });
        let db = world.seal();
        assert_eq!(
            imported(db, file, "lib"),
            expected.and_then(|pkg| packages(&[pkg]))
        );
        assert_eq!(imported(db, file, "only"), None);
        assert!(archive_module_named(db, file, "only").is_none());
    }
}
