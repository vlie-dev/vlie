// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use vlie_salsa::VlieDatabase;

#[test]
fn undetected_root_inherits_configured_target_on_an_older_jdk() {
    use vlie_core::JavaVersion;
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("A.java"), "class A {}").unwrap();
    std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
    std::fs::write(tmp.path().join("settings.gradle"), "").unwrap();
    let root_src = tmp.path().join("src/main/java");
    std::fs::create_dir_all(&root_src).unwrap();
    std::fs::write(root_src.join("Root.java"), "class Root {}").unwrap();
    let submodule = tmp.path().join("pinned");
    let sub_src = submodule.join("src/main/java");
    std::fs::create_dir_all(&sub_src).unwrap();
    std::fs::write(
        submodule.join("build.gradle"),
        "sourceCompatibility = \"27\"\n",
    )
    .unwrap();
    std::fs::write(sub_src.join("Pinned.java"), "class Pinned {}").unwrap();
    for detected in [JavaVersion::V21, JavaVersion::V25, JavaVersion::V27] {
        let mut vfs = Vfs::new();
        let reader = vfs.disk_reader();
        let mut db = VlieDatabase::new();
        let discovered = discover_modules(
            tmp.path(),
            &reader,
            resolve_modules(tmp.path()),
            &FxHashMap::default(),
            None,
            None,
            detected,
        );
        let report = apply_workspace_scan(&mut db, &mut vfs, discovered.read(&reader, || {}));
        let java_files: Vec<_> = report
            .files_indexed
            .into_iter()
            .filter(|&file| {
                vfs.file_path(file)
                    .extension()
                    .is_some_and(|ext| ext == "java")
            })
            .collect();
        assert_eq!(java_files.len(), 3);
        let mut config = vlie_project_model::Config::default();
        for target in [None, Some(JavaVersion(11)), Some(JavaVersion::V26), None] {
            config.project.java_version = target;
            crate::apply_language_versions(&mut db, &config);
            for &file in &java_files {
                let pinned = vfs.file_path(file).file_name().unwrap() == "Pinned.java";
                let expected = if pinned {
                    JavaVersion::V27
                } else {
                    target.unwrap_or(JavaVersion::LATEST)
                };
                let versions = vlie_salsa::resolve_target_versions(&db, file);
                assert_eq!(versions.java, expected, "{:?}", vfs.file_path(file));
                assert_eq!(versions.java_compiler, detected.max(expected));
                assert_eq!(
                    db.language_versions()
                        .unwrap()
                        .overrides(&db)
                        .contains_key(&file),
                    pinned
                );
            }
        }
    }
}

/// REQ-3418: a synced module's kotlinc arguments turn on the Kotlin
/// language features its files' feature-gated levels follow, and its
/// language version, given as a patch release, is read as its major and
/// minor numbers.
#[test]
fn a_modules_kotlinc_arguments_reach_its_files_language_features() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
    let src = tmp.path().join("src/main/kotlin");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("Main.kt"), "fun main() {}").unwrap();

    let config = vlie_project_model::ProjectConfig {
        model_features: 0,
        build_files: None,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: 1,
        synced_at: None,
        build_system: Some("gradle".to_string()),
        modules: vec![vlie_project_model::ModuleConfig {
            dependency_refs: Vec::new(),
            id: ":".to_string(),
            display_name: None,
            path: None,
            source_roots: vec![vlie_project_model::SourceRootConfig {
                path: "src/main/kotlin".to_string(),
                kind: "source".to_string(),
                language: Some("kotlin".to_string()),
                generated: false,
                package_prefix: None,
                excludes: Vec::new(),
            }],
            dependencies: Vec::new(),
            module_deps: Vec::new(),
            compiler: Some(vlie_project_model::CompilerConfig {
                java_release: None,
                java_source: None,
                java_target: None,
                kotlin_version: Some("2.1.20".to_string()),
                kotlin_api_version: None,
                kotlin_language_version: Some("2.3.0".to_string()),
                kotlin_plugin_ids: Vec::new(),
                annotation_processors: Vec::new(),
                java_compiler_args: Vec::new(),
                java_compiler_command_line: false,
                kotlin_compiler_args: vec![
                    "-XXLanguage:+ForbidParenthesizedLhsInAssignments".to_string(),
                ],
            }),
            compilations: Vec::new(),
            java_module: None,
            declared_java_module: None,
            coordinates: None,
            exported_classpath: Vec::new(),
            exported_classpath_incomplete: false,
            unresolved_dependencies: Vec::new(),
        }],
    };
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let main = report
        .files_indexed
        .iter()
        .copied()
        .find(|&id| vfs.file_path(id).file_name().unwrap() == "Main.kt")
        .unwrap();
    let versions = vlie_salsa::resolve_target_versions(&db, main);
    assert_eq!(versions.kotlin, vlie_core::KotlinVersion::V2_3);
    assert!(versions.kotlin_feature_enabled("ForbidParenthesizedLhsInAssignments"));
    assert_eq!(
        vlie_salsa::diagnostic_level(
            &db,
            main,
            vlie_diagnostics::DiagnosticKind::KWrappedLhsInAssignment
        ),
        vlie_diagnostics::Severity::Error
    );
}

/// REQ-9502: a synced module's declared Kotlin language version is its
/// `TargetVersions::kotlin`. Gradle sync records a declared
/// `languageVersion` as a `-language-version` argument of the module or
/// of a compilation and the plugin release, as three numbers, as
/// `kotlin_version`; Maven sync records `kotlin_language_version`. A
/// `-language-version` argument wins over `kotlin_language_version`, and
/// the plugin release stands in as its major and minor numbers.
#[test]
fn a_synced_modules_declared_kotlin_version_is_its_target() {
    struct Declared<'a> {
        version: Option<&'a str>,
        language: Option<&'a str>,
        module_args: &'a [&'a str],
        compilation_args: Option<&'a [&'a str]>,
    }
    let target = |build_system: &str, declared: Declared| {
        let args = |args: &[&str]| args.iter().map(|a| (*a).to_string()).collect::<Vec<_>>();
        let tmp = tempfile::TempDir::new().unwrap();
        let src = tmp.path().join("src/main/kotlin");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("Main.kt"), "fun main() {}").unwrap();
        let compiler = vlie_project_model::CompilerConfig {
            java_release: Some(17),
            java_source: None,
            java_target: None,
            kotlin_version: declared.version.map(str::to_string),
            kotlin_api_version: None,
            kotlin_language_version: declared.language.map(str::to_string),
            kotlin_plugin_ids: Vec::new(),
            annotation_processors: Vec::new(),
            java_compiler_args: Vec::new(),
            java_compiler_command_line: false,
            kotlin_compiler_args: args(declared.module_args),
        };
        let config = vlie_project_model::ProjectConfig {
            model_features: 0,
            build_files: None,
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 1,
            synced_at: None,
            build_system: Some(build_system.to_string()),
            modules: vec![vlie_project_model::ModuleConfig {
                dependency_refs: Vec::new(),
                id: ":".to_string(),
                display_name: None,
                path: None,
                source_roots: vec![vlie_project_model::SourceRootConfig {
                    path: "src/main/kotlin".to_string(),
                    kind: "source".to_string(),
                    language: Some("kotlin".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                }],
                dependencies: Vec::new(),
                module_deps: Vec::new(),
                compiler: Some(compiler),
                compilations: declared
                    .compilation_args
                    .map(|compilation_args| vlie_project_model::CompilationConfig {
                        name: "main".to_string(),
                        source_roots: vec!["src/main/kotlin".to_string()],
                        scopes: vec!["compile".to_string()],
                        kotlin_compiler_args: Some(args(compilation_args)),
                        ..Default::default()
                    })
                    .into_iter()
                    .collect(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }],
        };
        vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        assert_eq!(report.files_indexed.len(), 1);
        vlie_salsa::resolve_target_versions(&db, report.files_indexed[0]).kotlin
    };
    let none = Declared {
        version: None,
        language: None,
        module_args: &[],
        compilation_args: None,
    };
    let cases = [
        // The plugin release stands in as its major and minor numbers.
        (
            "gradle",
            Declared {
                version: Some("2.0.0"),
                ..none
            },
            vlie_core::KotlinVersion::new(2, 0),
        ),
        // A declared `languageVersion`, as Gradle sync writes it.
        (
            "gradle",
            Declared {
                version: Some("2.0.0"),
                module_args: &["-language-version", "2.3"],
                ..none
            },
            vlie_core::KotlinVersion::V2_3,
        ),
        (
            "gradle",
            Declared {
                version: Some("2.0.0"),
                compilation_args: Some(&["-language-version", "2.3"]),
                ..none
            },
            vlie_core::KotlinVersion::V2_3,
        ),
        // The arguments win over `kotlin_language_version`.
        (
            "maven",
            Declared {
                version: Some("2.1.20"),
                language: Some("2.3"),
                module_args: &["-language-version=2.0"],
                ..none
            },
            vlie_core::KotlinVersion::new(2, 0),
        ),
        (
            "maven",
            Declared {
                version: Some("2.1.20"),
                language: Some("2.3"),
                ..none
            },
            vlie_core::KotlinVersion::V2_3,
        ),
        ("maven", none, vlie_core::KotlinVersion::default()),
    ];
    for (build_system, declared, expected) in cases {
        assert_eq!(target(build_system, declared), expected);
    }
}

/// REQ-9721: a module whose kotlinc arguments carry `-Wextra` runs the
/// K29 `-Wextra` checks on its files, a module with
/// `-Xuse-fir-experimental-checkers` runs EMPTY_RANGE, and a module with
/// neither leaves them off.
#[test]
fn a_modules_wextra_turns_on_the_k29_checks() {
    let check = |args: &[&str], off: &[&str], levels: &[(&str, vlie_diagnostics::Severity)]| {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
        let src = tmp.path().join("src/main/kotlin");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("Main.kt"), "fun main() { val x = 1 }").unwrap();
        let config = vlie_project_model::ProjectConfig {
            model_features: 0,
            build_files: None,
            module_edges_complete: None,
            included_builds: Vec::new(),
            failed_builds: Vec::new(),
            jar_pool: Vec::new(),
            working_set: Vec::new(),
            version: 1,
            synced_at: None,
            build_system: Some("gradle".to_string()),
            modules: vec![vlie_project_model::ModuleConfig {
                dependency_refs: Vec::new(),
                id: ":".to_string(),
                display_name: None,
                path: None,
                source_roots: vec![vlie_project_model::SourceRootConfig {
                    path: "src/main/kotlin".to_string(),
                    kind: "source".to_string(),
                    language: Some("kotlin".to_string()),
                    generated: false,
                    package_prefix: None,
                    excludes: Vec::new(),
                }],
                dependencies: Vec::new(),
                module_deps: Vec::new(),
                compiler: Some(vlie_project_model::CompilerConfig {
                    java_release: None,
                    java_source: None,
                    java_target: None,
                    kotlin_version: Some("2.1.20".to_string()),
                    kotlin_api_version: None,
                    kotlin_language_version: None,
                    kotlin_plugin_ids: Vec::new(),
                    annotation_processors: Vec::new(),
                    java_compiler_args: Vec::new(),
                    java_compiler_command_line: false,
                    kotlin_compiler_args: args.iter().map(|a| a.to_string()).collect(),
                }),
                compilations: Vec::new(),
                java_module: None,
                declared_java_module: None,
                coordinates: None,
                exported_classpath: Vec::new(),
                exported_classpath_incomplete: false,
                unresolved_dependencies: Vec::new(),
            }],
        };
        vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();
        let mut db = VlieDatabase::new();
        let mut vfs = Vfs::new();
        let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let main = report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id).file_name().unwrap() == "Main.kt")
            .unwrap();
        let config = vlie_salsa::DiagnosticsConfig::new(
            &db,
            off.iter().map(|c| c.to_string()).collect(),
            Default::default(),
            levels.iter().map(|(c, s)| (c.to_string(), *s)).collect(),
            Default::default(),
            true,
            None,
            None,
        );
        vlie_salsa::Db::set_diagnostics_config(&mut db, config);
        vlie_diagnostics::DiagnosticKind::ALL
            .iter()
            .copied()
            .filter(|kind| kind.kotlinc_extra_warning() || kind.kotlinc_experimental_checker())
            .map(|kind| vlie_salsa::check_enabled(&db, main, kind))
            .collect::<Vec<_>>()
    };
    use vlie_diagnostics::Severity;
    let (on, off) = (true, false);
    assert_eq!(
        check(&["-Wextra"], &[], &[]),
        [on, on, on, on, on, on, on, off],
        "`-Wextra` turns on UNREACHABLE_CODE and the theme-29 warnings, not EMPTY_RANGE"
    );
    assert_eq!(
        check(&["-Xuse-fir-experimental-checkers"], &[], &[]),
        [off, off, off, off, off, off, off, on]
    );
    assert_eq!(check(&["-progressive"], &[], &[]), [off; 8]);
    assert_eq!(check(&[], &[], &[]), [off; 8]);
    // kotlinc prints no warning under `-nowarn`, the flags included.
    assert_eq!(
        check(
            &["-Wextra", "-Xuse-fir-experimental-checkers", "-nowarn"],
            &[],
            &[]
        ),
        [off; 8]
    );
    // A `[lint.rules]` entry decides per code: `"off"` silences one
    // code and leaves the others on, and a level turns a code on in a
    // module without `-Wextra`.
    assert_eq!(
        check(&["-Wextra"], &["K29001"], &[]),
        [on, off, on, on, on, on, on, off]
    );
    assert_eq!(
        check(&["-Wextra"], &[], &[("K29002", Severity::Error)]),
        [on, on, on, on, on, on, on, off]
    );
    assert_eq!(
        check(&[], &[], &[("K29002", Severity::Error)]),
        [off, off, on, off, off, off, off, off]
    );
    assert_eq!(
        check(&[], &[], &[("K32002", Severity::Warning)]),
        [off, off, off, off, off, off, off, on]
    );
}

/// REQ-8268, REQ-8269, REQ-8271: a Java file decodes with its module's
/// `-encoding`, a module that states none decodes as UTF-8 and records
/// the byte it can't map, and a file read again decodes the same way.
#[test]
fn each_module_decodes_its_files_with_its_own_encoding() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("pom.xml"), "<project/>").unwrap();
    // The two files differ, as byte-identical files are one file.
    for (dir, text) in [
        ("latin/src", b"class A { String s = \"\xe9\"; }"),
        ("plain/src", b"class B { String s = \"\xe9\"; }"),
    ] {
        let src = tmp.path().join(dir);
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("A.java"), text).unwrap();
    }
    let module = |id: &str, args: &[&str]| vlie_project_model::ModuleConfig {
        dependency_refs: Vec::new(),
        id: id.to_string(),
        display_name: None,
        path: Some(id.trim_start_matches(':').to_string()),
        source_roots: vec![vlie_project_model::SourceRootConfig {
            path: format!("{}/src", id.trim_start_matches(':')),
            kind: "source".to_string(),
            language: Some("java".to_string()),
            generated: false,
            package_prefix: None,
            excludes: Vec::new(),
        }],
        dependencies: Vec::new(),
        module_deps: Vec::new(),
        compiler: Some(vlie_project_model::CompilerConfig {
            java_release: None,
            java_source: None,
            java_target: None,
            kotlin_version: None,
            kotlin_api_version: None,
            kotlin_language_version: None,
            kotlin_plugin_ids: Vec::new(),
            annotation_processors: Vec::new(),
            java_compiler_args: args.iter().map(|a| a.to_string()).collect(),
            java_compiler_command_line: false,
            kotlin_compiler_args: Vec::new(),
        }),
        compilations: Vec::new(),
        java_module: None,
        declared_java_module: None,
        coordinates: None,
        exported_classpath: Vec::new(),
        exported_classpath_incomplete: false,
        unresolved_dependencies: Vec::new(),
    };
    let config = vlie_project_model::ProjectConfig {
        model_features: 0,
        module_edges_complete: None,
        included_builds: Vec::new(),
        failed_builds: Vec::new(),
        build_files: None,
        jar_pool: Vec::new(),
        working_set: Vec::new(),
        version: 1,
        synced_at: None,
        build_system: Some("maven".to_string()),
        modules: vec![
            module(":latin", &["-encoding", "ISO-8859-1"]),
            module(":plain", &[]),
        ],
    };
    vlie_sync_core::write_project_config(tmp.path(), &config).unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let file = |vfs: &Vfs, dir: &str| vfs.lookup(&tmp.path().join(dir).join("A.java")).unwrap();
    let latin = file(&vfs, "latin/src");
    let plain = file(&vfs, "plain/src");
    let source = |id| db.lookup_file(id).unwrap();
    assert_eq!(
        source(latin).content(&db).as_ref(),
        "class A { String s = \"\u{e9}\"; }"
    );
    assert_eq!(source(latin).undecodable(&db), None);
    assert_eq!(
        source(plain).content(&db).as_ref(),
        "class B { String s = \"\u{fffd}\"; }"
    );
    let undecodable = source(plain).undecodable(&db).unwrap();
    assert_eq!(undecodable.encoding, "UTF-8");
    assert_eq!(undecodable.sequences[0].hex(), "E9");

    std::fs::write(
        tmp.path().join("latin/src/A.java"),
        b"class A { String s = \"\xfe\"; }",
    )
    .unwrap();
    vfs.load_file(latin).unwrap();
    assert_eq!(
        vfs.content(latin).as_ref(),
        "class A { String s = \"\u{fe}\"; }"
    );
    assert_eq!(vfs.undecodable(latin), None);
}

#[test]
fn bootstrap_resolves_per_module_java_version_in_multi_module_workspace() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
    std::fs::write(tmp.path().join("settings.gradle"), "").unwrap();
    let root_src = tmp.path().join("src/main/java");
    std::fs::create_dir_all(&root_src).unwrap();
    std::fs::write(root_src.join("Root.java"), "class Root {}").unwrap();

    let submodule = tmp.path().join("submodule");
    std::fs::create_dir_all(&submodule).unwrap();
    std::fs::write(
        submodule.join("build.gradle"),
        "sourceCompatibility = \"11\"\n",
    )
    .unwrap();
    let sub_src = submodule.join("src/main/java");
    std::fs::create_dir_all(&sub_src).unwrap();
    std::fs::write(sub_src.join("Sub.java"), "class Sub {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let root_file = report
        .files_indexed
        .iter()
        .copied()
        .find(|&id| vfs.file_path(id).file_name().unwrap() == "Root.java")
        .unwrap();
    let sub_file = report
        .files_indexed
        .iter()
        .copied()
        .find(|&id| vfs.file_path(id).file_name().unwrap() == "Sub.java")
        .unwrap();

    let language_versions = db.language_versions().expect("versions should be set");
    // The root module declared no sourceCompatibility, so it falls back to latest.
    assert_eq!(
        language_versions.resolve(&db, root_file).java,
        vlie_core::JavaVersion::default()
    );
    // The submodule's own sourceCompatibility must win for its own files.
    assert_eq!(
        language_versions.resolve(&db, sub_file).java,
        vlie_core::JavaVersion(11)
    );
}

#[test]
fn bootstrap_resolves_per_module_kotlin_version_in_multi_module_workspace() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("build.gradle"), "").unwrap();
    std::fs::write(tmp.path().join("settings.gradle"), "").unwrap();
    let root_src = tmp.path().join("src/main/kotlin");
    std::fs::create_dir_all(&root_src).unwrap();
    std::fs::write(root_src.join("Root.kt"), "class Root").unwrap();

    let submodule = tmp.path().join("submodule");
    std::fs::create_dir_all(&submodule).unwrap();
    std::fs::write(
        submodule.join("build.gradle"),
        "kotlinOptions {\n    languageVersion = \"2.3\"\n}\n",
    )
    .unwrap();
    let sub_src = submodule.join("src/main/kotlin");
    std::fs::create_dir_all(&sub_src).unwrap();
    std::fs::write(sub_src.join("Sub.kt"), "class Sub").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());

    let root_file = report
        .files_indexed
        .iter()
        .copied()
        .find(|&id| vfs.file_path(id).file_name().unwrap() == "Root.kt")
        .unwrap();
    let sub_file = report
        .files_indexed
        .iter()
        .copied()
        .find(|&id| vfs.file_path(id).file_name().unwrap() == "Sub.kt")
        .unwrap();

    let language_versions = db.language_versions().expect("versions should be set");
    // The root module declared no languageVersion, so it falls back to latest.
    assert_eq!(
        language_versions.resolve(&db, root_file).kotlin,
        vlie_core::KotlinVersion::default()
    );
    // The submodule's own languageVersion must win for its own files.
    assert_eq!(
        language_versions.resolve(&db, sub_file).kotlin,
        vlie_core::KotlinVersion::new(2, 3)
    );
}

#[test]
fn bootstrap_resolves_maven_module_java_and_kotlin_version() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(
        tmp.path().join("pom.xml"),
        "<project><properties>\
         <maven.compiler.release>17</maven.compiler.release>\
         <kotlin.compiler.languageVersion>2.3</kotlin.compiler.languageVersion>\
         </properties></project>",
    )
    .unwrap();
    let src = tmp.path().join("src/main/kotlin");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("Foo.kt"), "class Foo").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    assert_eq!(report.files_indexed.len(), 1);

    let language_versions = db.language_versions().expect("versions should be set");
    let target = language_versions.resolve(&db, report.files_indexed[0]);
    assert_eq!(target.java, vlie_core::JavaVersion(17));
    assert_eq!(target.kotlin, vlie_core::KotlinVersion::new(2, 3));
}

#[test]
fn synced_module_with_compilationless_kotlin_root_sets_kotlin_compiler() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("other")).unwrap();
    std::fs::write(root.join("src/App.kt"), "class App\n").unwrap();
    std::fs::write(root.join("other/Other.java"), "class Other {}\n").unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{
            "version": 4,
            "build_system": "gradle",
            "modules": [{
                "id": ":app",
                "path": ".",
                "source_roots": [
                    {"path": "src", "kind": "source", "language": "kotlin"},
                    {"path": "other", "kind": "source", "language": "java"}
                ],
                "compilations": [{
                    "name": "other",
                    "source_roots": ["other"],
                    "scopes": ["compile"]
                }],
                "compiler": {"kotlin_version": "2.1.20"},
                "dependencies": []
            }]
        }"#,
    )
    .unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = bootstrap_workspace(&mut db, &mut vfs, root);
    assert!(report.model_warning.is_none(), "{:?}", report.model_warning);
    let file = vfs.lookup(&root.join("src/App.kt")).unwrap();
    let target = db.language_versions().unwrap().resolve(&db, file);
    assert_eq!(
        target.kotlin_compiler,
        vlie_core::KotlinCompilerVersion::of_release("2.1.20")
    );
}
