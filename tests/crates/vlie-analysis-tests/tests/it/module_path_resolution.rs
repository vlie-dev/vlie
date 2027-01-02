// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Module graph construction, resolution, and readability tests.

use vlie_core::Language;

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_analysis_modules::module_graph::module_path::{path_modules, unnamed_module_resolved};
use vlie_analysis_modules::module_graph::{
    JdkModule, ModuleGraph, ModulePath, PackageDir, RequiresDir,
};

/// Of two module-path archives that are both module `dup`, the unnamed
/// module follows the `requires` of the one first on the module path,
/// as javac's module finder takes the first module of each name, though
/// the classpath pool lists the other first.
#[test]
fn the_first_module_path_module_of_a_name_decides_its_requires() {
    if vlie_gold::jdk_jar_entry().is_none() {
        return;
    }
    let fixture = "// ===== file: modulepath/adep/module-info.java =====\n\
                   module adep {}\n\
                   // ===== file: modulepath/bdep/module-info.java =====\n\
                   module bdep {}\n\
                   // ===== file: modulepath/dupa/module-info.java =====\n\
                   module dup { requires adep; }\n\
                   // ===== file: modulepath/dupb/module-info.java =====\n\
                   module dup { requires bdep; }\n";
    let files = vlie_fixtures::split_multi_file_fixture(fixture, Language::Java);
    let jars = vlie_gold::module_path::build_jars(&files).unwrap();
    let jar = |name: &str| {
        jars.iter()
            .find(|jar| jar.path.ends_with(format!("{name}.jar")))
            .unwrap_or_else(|| panic!("the archive {name}.jar"))
            .path
            .clone()
    };
    let mut db = vlie_test_mocks::TestDb::new();
    db.add_file_at("src/A.java", "class A {}\n", Language::Java);
    let pool: Arc<[vlie_salsa::JarEntry]> = Arc::from(jars.clone());
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), pool);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let module_path = [jar("adep"), jar("bdep"), jar("dupb"), jar("dupa")];
    let path = path_modules(db.db(), &module_path);
    let graph = ModuleGraph {
        modules: Arc::default(),
        has_named_module: false,
        jdk_modules: Arc::default(),
    };
    let options = vlie_salsa::JavacOptions {
        add_modules: vec![SmolStr::new("dup")],
        ..Default::default()
    };
    let resolved = unnamed_module_resolved(&graph, &options, &path, vlie_core::JavaVersion::LATEST);
    assert!(resolved.contains("bdep"), "resolved: {resolved:?}");
    assert!(!resolved.contains("adep"), "resolved: {resolved:?}");
}

/// javac's default roots for the unnamed module depend on the target
/// (`Modules.setupAllModules`, `Target.allApiModulesAreRoots`): from
/// Java 11 every system module exporting an API is a root; below it only
/// `java.se` and the API modules outside `java.*`, or every observable
/// system module when `java.se` isn't observable.
#[test]
fn unnamed_module_roots_follow_the_compilations_target() {
    let jdk = |name: &str, requires: &[&str], exports_api: bool| JdkModule {
        name: SmolStr::new(name),
        requires: requires
            .iter()
            .map(|r| RequiresDir {
                name: SmolStr::new(r),
                transitive: true,
            })
            .collect(),
        exports: exports_api
            .then(|| PackageDir {
                package: SmolStr::new(name),
                targets: Vec::new(),
            })
            .into_iter()
            .collect(),
        packages: vec![SmolStr::new(name)],
        deprecation: None,
        not_resolved_by_default: false,
    };
    let graph = |with_java_se: bool| ModuleGraph {
        modules: Arc::default(),
        has_named_module: false,
        jdk_modules: [
            jdk("java.base", &[], true),
            jdk("java.sql", &["java.base"], true),
            jdk("java.se", &["java.sql"], false),
            jdk("java.xml.bind", &[], true),
            jdk("jdk.httpserver", &[], true),
            jdk("jdk.internal.le", &[], false),
        ]
        .into_iter()
        .filter(|m| with_java_se || m.name != "java.se")
        .collect(),
    };
    let resolved = |with_java_se: bool, target: u8| {
        let mut names: Vec<SmolStr> = unnamed_module_resolved(
            &graph(with_java_se),
            &vlie_salsa::JavacOptions::default(),
            &ModulePath::default(),
            vlie_core::JavaVersion(target),
        )
        .into_iter()
        .collect();
        names.sort();
        names
    };

    assert_eq!(
        resolved(true, 10),
        ["java.base", "java.se", "java.sql", "jdk.httpserver"],
        "below 11, java.se and the non-java.* API modules are roots"
    );
    assert_eq!(
        resolved(true, 11),
        ["java.base", "java.sql", "java.xml.bind", "jdk.httpserver"],
        "from 11, every API module is a root, and java.se exports no API"
    );
    assert_eq!(
        resolved(false, 10),
        [
            "java.base",
            "java.sql",
            "java.xml.bind",
            "jdk.httpserver",
            "jdk.internal.le"
        ],
        "below 11 without java.se, every observable system module is a root"
    );
}
