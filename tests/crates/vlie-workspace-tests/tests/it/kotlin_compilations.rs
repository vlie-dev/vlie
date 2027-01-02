// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A single physical file participates in distinct Kotlin compilation views.

use vlie_salsa::{VlieDatabase, can_read_internal, kotlinc_options_of};
use vlie_vfs::Vfs;

#[test]
fn shared_source_has_transitive_views_and_directed_friends() {
    let dir = tempfile::tempdir().expect("Kotlin compilation fixture");
    let root = dir
        .path()
        .canonicalize()
        .expect("Kotlin compilation fixture");
    for path in ["shared", "tests", ".vlie"] {
        std::fs::create_dir(root.join(path)).expect("Kotlin compilation fixture");
    }
    std::fs::write(root.join("shared/Common.kt"), "internal class Common")
        .expect("Kotlin compilation fixture");
    std::fs::write(root.join("tests/Test.kt"), "class Test").expect("Kotlin compilation fixture");
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version":3,"modules":[{"id":"app",
        "source_roots":[{"path":"shared","kind":"source","language":"kotlin"},
          {"path":"tests","kind":"test","language":"kotlin"}],
        "compilations":[
          {"name":"commonMain","target_platform":"common","source_roots":["shared"],"scopes":[]},
          {"name":"nativeMain","target_platform":"native","kmp_depends_on":["commonMain"],
           "source_roots":[],"scopes":[]},
          {"name":"appleMain","target_platform":"native","kmp_depends_on":["nativeMain"],
           "source_roots":[],"scopes":[],"kotlin_compiler_args":["-Xcontext-parameters"]},
          {"name":"commonTest","target_platform":"common","friend_compilations":["commonMain"],
           "source_roots":[],"scopes":["test"]},
          {"name":"appleTest","target_platform":"native","friend_compilations":["appleMain"],"kmp_depends_on":["commonTest"],
           "source_roots":["tests"],"scopes":["test"]}]}]}"#,
    )
    .expect("Kotlin compilation fixture");
    let mut db = VlieDatabase::default();
    vlie_workspace::bootstrap_workspace(&mut db, &mut Vfs::new(), &root);
    let table = db.file_compilations().expect("Kotlin compilation fixture");
    let file = |name: &str| {
        *table
            .by_file(&db)
            .iter()
            .find(|(_, id)| id.name == name)
            .expect("Kotlin compilation fixture")
            .0
    };
    let main = file("appleMain");
    let test = file("appleTest");
    assert_ne!(file("commonMain"), main);
    assert!(can_read_internal(&db, main, file("commonMain")));
    assert!(can_read_internal(&db, test, main));
    assert!(can_read_internal(&db, test, file("nativeMain")));
    assert!(can_read_internal(&db, test, file("commonMain")));
    assert!(!can_read_internal(&db, main, test));
    assert!(
        kotlinc_options_of(&db, main)
            .expect("Kotlin compilation fixture")
            .context_parameters
    );
}

/// A compilation carries the version of the compiler its module records, and
/// none where the module records none.
#[test]
fn a_compilation_knows_the_kotlin_compiler_of_its_module() {
    use vlie_core::KotlinCompilerVersion;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    let mut modules = Vec::new();
    for (id, version) in [("stated", Some("2.4.20")), ("unstated", None)] {
        let path = format!("{id}/src");
        let source = root.join(&path);
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("A.kt"), "class A").unwrap();
        let mut compiler = serde_json::json!({"kotlin_language_version": "2.2"});
        if let Some(version) = version {
            compiler["kotlin_version"] = version.into();
        }
        modules.push(
            serde_json::json!({"id": id, "path": id, "compiler": compiler,
            "source_roots": [{"path": path, "kind": "source", "language": "kotlin"}],
            "compilations": [{"name": "main", "target_platform": "jvm",
                "source_roots": [path], "scopes": ["compile"]}]}),
        );
    }
    let model = serde_json::json!({"version": 4, "build_system": "gradle", "modules": modules});
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    let mut db = VlieDatabase::default();
    vlie_workspace::bootstrap_workspace(&mut db, &mut Vfs::new(), &root);
    let table = db.file_compilations().unwrap();
    let versions = |module: &str| {
        let by_file = table.by_file(&db);
        let (&file, _) = by_file.iter().find(|(_, id)| id.module == module).unwrap();
        vlie_salsa::resolve_target_versions(&db, file)
    };
    let stated = versions("stated");
    assert_eq!(
        stated.kotlin_compiler,
        Some(KotlinCompilerVersion::new(2, 4, 20))
    );
    assert_eq!(stated.kotlin, vlie_core::KotlinVersion::V2_2);
    assert_eq!(versions("unstated").kotlin_compiler, None);
}

/// The common test compilation uses both components of its selected test
/// metadata dependency under the Kotlin 2.1 visibility rule. Native and JVM
/// resolve the root module; JS and Wasm resolve separate test modules.
#[test]
fn common_test_reads_annotation_and_assertion_components() {
    use vlie_diagnostics::{DiagnosticKind, Severity};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    // The fixture contains metadata compiled from the two sources in
    // fixtures/kmp/test-metadata with KotlinMetadataCompiler -Xmetadata-klib.
    // Like kotlin-test 2.1.21-all.jar, it declares commonMain in its
    // project structure but contains only the two more specific components.
    let dependency = root.join("fixture-test-all.jar");
    std::fs::write(
        &dependency,
        include_bytes!("../fixtures/kmp/fixture-test-all.jar"),
    )
    .unwrap();
    let stdlib = root.join("common.klib");
    std::fs::write(
        &stdlib,
        include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/common.klib"),
    )
    .unwrap();
    std::fs::create_dir_all(root.join("src/commonTest/kotlin")).unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    let source = r#"import fixture.test.Test
import fixture.test.assertEquals
import fixture.test.assertTrue
class SampleTest {
    @Test fun check() {
        assertEquals(1, 1)
        assertTrue(true)
        missingTest()
    }
}
"#;
    std::fs::write(root.join("src/commonTest/kotlin/SampleTest.kt"), source).unwrap();
    let mut model = serde_json::json!({
        "version": 4,
        "build_system": "gradle",
        "jar_pool": [
            {"id": "org.jetbrains.kotlin:kotlin-test:2.1.21", "group": "org.jetbrains.kotlin",
                "artifact": "kotlin-test", "version": "2.1.21", "path": dependency},
            {"id": "org.jetbrains.kotlin:kotlin-stdlib:2.4.20", "group": "org.jetbrains.kotlin",
                "artifact": "kotlin-stdlib", "version": "2.4.20", "path": stdlib}
        ],
        "modules": [{"id": "app", "path": ".",
            "source_roots": [{"path": "src/commonTest/kotlin", "kind": "test", "language": "kotlin"}],
            "dependency_refs": [{"ref": 0, "scope": "commonTest"}, {"ref": 1, "scope": "commonTest"}],
            "compilations": [
                {"name": "commonTest", "target_platform": "common",
                    "source_roots": ["src/commonTest/kotlin"], "scopes": ["commonTest"],
                    "classpath": [{"ref": 0}, {"ref": 1}]},
                {"name": "jvmTest", "target_platform": "jvm", "kmp_default_source_set": true,
                    "kmp_depends_on": ["commonTest"], "source_roots": [], "scopes": ["jvmTest"],
                    "kmp_variants": {"org.jetbrains.kotlin:kotlin-test": ["jvmApiElements", "jvmJUnitApiElements"]}},
                {"name": "iosArm64Test", "target_platform": "native", "kmp_default_source_set": true,
                    "kmp_depends_on": ["commonTest"], "source_roots": [], "scopes": ["iosArm64Test"],
                    "kmp_variants": {"org.jetbrains.kotlin:kotlin-stdlib": ["nativeApiElements"],
                        "org.jetbrains.kotlin:kotlin-test": ["nativeApiElements"]}},
                {"name": "jsTest", "target_platform": "js", "kmp_default_source_set": true,
                    "kmp_depends_on": ["commonTest"], "source_roots": [], "scopes": ["jsTest"],
                    "kmp_variants": {"org.jetbrains.kotlin:kotlin-test-js": ["jsApiElements-published"]}},
                {"name": "wasmJsTest", "target_platform": "wasm", "kmp_default_source_set": true,
                    "kmp_depends_on": ["commonTest"], "source_roots": [], "scopes": ["wasmJsTest"],
                    "kmp_variants": {"org.jetbrains.kotlin:kotlin-test-wasm-js": ["wasmJsApiElements-published"]}},
                {"name": "wasmWasiTest", "target_platform": "wasm", "kmp_default_source_set": true,
                    "kmp_depends_on": ["commonTest"], "source_roots": [], "scopes": ["wasmWasiTest"],
                    "kmp_variants": {"org.jetbrains.kotlin:kotlin-test-wasm-wasi": ["wasmWasiApiElements-published"]}}
            ]}]
    });
    for rule in ["resolved-platforms", "all-platforms"] {
        model["modules"][0]["compilations"][0]["kmp_metadata_visibility"] = rule.into();
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
        let mut db = VlieDatabase::default();
        let mut vfs = Vfs::new();
        let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
        let warnings = vlie_workspace::bootstrap_classpath(&mut db, &root);
        let classpath = db.classpath().expect("bootstrapped classpath");
        let mut components: Vec<_> = classpath
            .jars(&db)
            .iter()
            .filter(|jar| jar.path == dependency)
            .filter_map(|jar| jar.source_set.as_deref())
            .collect();
        components.sort_unstable();
        assert_eq!(
            components,
            ["annotationsCommonMain", "assertionsCommonMain"],
            "composite archive components in the classpath pool: {warnings:?}"
        );
        let table = db.file_compilations().unwrap();
        let file = report
            .files_indexed
            .iter()
            .copied()
            .find(|&file| {
                table
                    .compilation_of(&db, file)
                    .is_some_and(|id| id.name == "commonTest")
            })
            .expect("commonTest compilation view");
        let diagnostics = vlie_analysis::all_diagnostics(&db, db.lookup_file(file).unwrap());
        // The Kotlin metadata compiler reports only missingTest as unresolved
        // when compiling this source with both fixture components.
        let errors: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.kind.default_severity() == Severity::Error)
            .map(|d| (d.kind, d.args.first().map(|name| name.as_str())))
            .collect();
        if rule == "resolved-platforms" {
            assert_eq!(
                errors,
                [(DiagnosticKind::KUnresolvedReference, Some("missingTest"))],
                "commonTest must resolve both metadata components"
            );
        } else {
            assert_eq!(errors.len(), 6, "all-platform visibility: {errors:?}");
            for name in ["Test", "assertEquals", "assertTrue"] {
                assert!(
                    errors.iter().any(|(kind, arg)| {
                        *kind == DiagnosticKind::KUnresolvedImport
                            && arg.is_some_and(|arg| arg.ends_with(name))
                    }),
                    "expected unresolved import {name}: {errors:?}"
                );
            }
            for name in ["assertEquals", "assertTrue", "missingTest"] {
                assert!(errors.contains(&(DiagnosticKind::KUnresolvedReference, Some(name))));
            }
        }
    }
}

/// A Kotlin compilation with `-jvm-target 1.8` and no `-Xjdk-release` reads its
/// toolchain JDK rather than `compileJava`'s `--release 8`, so JDK 11+ APIs
/// such as `Path.of` resolve in Kotlin while remaining unresolved in Java files
/// compiled with `--release 8` and in Kotlin files compiled with
/// `-Xjdk-release=1.8`.
#[test]
fn kotlin_jvm_target_8_reads_toolchain_jdk_not_java_release() {
    use std::path::Path;
    use vlie_diagnostics::{DiagnosticKind, Severity};

    let Some(image) = vlie_binary_archives::detect_jdk()
        .path()
        .map(Path::to_path_buf)
    else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    if vlie_library_index::jdk_release_view(&image, 8).is_none() {
        vlie_test_support::lacks("JDK ct.sym for release 8", false);
        return;
    }
    let Some(java_home) = image
        .ancestors()
        .find(|dir| dir.join("release").is_file())
        .map(Path::to_path_buf)
    else {
        vlie_test_support::lacks("a JDK home with a release file", false);
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("src/main/kotlin/h4")).unwrap();
    std::fs::create_dir_all(root.join("src/main/java/h4")).unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();

    let kt_path = root.join("src/main/kotlin/h4/Files.kt");
    std::fs::write(
        &kt_path,
        r#"package h4
import java.nio.file.Path
class Files(val base: Path) {
    constructor(base: String) : this(Path.of(base))
    fun missing(base: String) = Path.missing(base)
}
"#,
    )
    .unwrap();

    let java_path = root.join("src/main/java/h4/JavaFiles.java");
    std::fs::write(
        &java_path,
        r#"package h4;
import java.nio.file.Path;
class JavaFiles {
    Path open(String base) {
        return Path.of(base);
    }
}
"#,
    )
    .unwrap();

    let run = |kotlin_args: &[&str]| {
        let model = serde_json::json!({
            "version": 4,
            "build_system": "gradle",
            "modules": [{
                "id": ":hoplite-core",
                "path": ".",
                "compiler": {"java_release": 8},
                "source_roots": [
                    {"path": "src/main/kotlin", "kind": "source", "language": "kotlin"},
                    {"path": "src/main/java", "kind": "source", "language": "java"}
                ],
                "compilations": [{
                    "name": "main",
                    "target_platform": "jvm",
                    "source_roots": ["src/main/kotlin", "src/main/java"],
                    "scopes": ["compile"],
                    "java_release": 8,
                    "java_home": java_home,
                    "kotlin_compiler_args": kotlin_args
                }]
            }]
        });
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();

        let mut db = VlieDatabase::default();
        let mut vfs = Vfs::new();
        let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
        let _warnings = vlie_workspace::bootstrap_classpath(&mut db, &root);

        let errors_for = |target: &Path| {
            let file_id = report
                .files_indexed
                .iter()
                .copied()
                .find(|&id| vfs.file_path(id) == target)
                .expect("indexed source file");
            vlie_analysis::all_diagnostics(&db, db.lookup_file(file_id).unwrap())
                .iter()
                .filter(|d| d.kind.default_severity() == Severity::Error)
                .map(|d| (d.kind, d.args.first().map(ToString::to_string)))
                .collect::<Vec<_>>()
        };

        (errors_for(&kt_path), errors_for(&java_path))
    };

    // Without `-Xjdk-release`, kotlinc compiles against the toolchain JDK
    // (where `Path.of` exists), while javac still compiles Java sources with
    // `--release 8` (where `Path.of` does not exist).
    let (kt_errors, java_errors) = run(&["-jvm-target", "1.8"]);
    assert_eq!(
        kt_errors,
        [(
            DiagnosticKind::KUnresolvedReference,
            Some("missing".to_string())
        )],
        "Kotlin with -jvm-target 1.8 and no -Xjdk-release must resolve Path.of from the toolchain JDK"
    );
    assert!(
        !java_errors.is_empty(),
        "Java with --release 8 must still reject Path.of"
    );

    // With `-Xjdk-release=1.8`, kotlinc also restricts the JDK API to release 8.
    let (kt_release_errors, _) = run(&["-jvm-target", "1.8", "-Xjdk-release=1.8"]);
    assert_eq!(
        kt_release_errors,
        [
            (DiagnosticKind::KUnresolvedReference, Some("of".to_string())),
            (
                DiagnosticKind::KUnresolvedReference,
                Some("missing".to_string())
            ),
        ],
        "Kotlin with -Xjdk-release=1.8 must reject Path.of"
    );
}

/// Sibling: `-Xjdk-release=1.8` restricts Kotlin files to Java 8's API without
/// restricting Java files in the same compilation when `compileJava` targets
/// `--release 17`.
#[test]
fn kotlin_jdk_release_restricts_kotlin_without_affecting_java() {
    use std::path::Path;
    use vlie_diagnostics::{DiagnosticKind, Severity};

    let Some(image) = vlie_binary_archives::detect_jdk()
        .path()
        .map(Path::to_path_buf)
    else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    if vlie_library_index::jdk_release_view(&image, 8).is_none()
        || vlie_library_index::jdk_release_view(&image, 17).is_none()
    {
        vlie_test_support::lacks("JDK ct.sym for releases 8 and 17", false);
        return;
    }
    let Some(java_home) = image
        .ancestors()
        .find(|dir| dir.join("release").is_file())
        .map(Path::to_path_buf)
    else {
        vlie_test_support::lacks("a JDK home with a release file", false);
        return;
    };

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("src/main/kotlin/h4")).unwrap();
    std::fs::create_dir_all(root.join("src/main/java/h4")).unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();

    let kt_path = root.join("src/main/kotlin/h4/Files.kt");
    std::fs::write(
        &kt_path,
        r#"package h4
import java.nio.file.Path
class Files(val base: Path) {
    constructor(base: String) : this(Path.of(base))
}
"#,
    )
    .unwrap();

    let java_path = root.join("src/main/java/h4/JavaFiles.java");
    std::fs::write(
        &java_path,
        r#"package h4;
import java.nio.file.Path;
class JavaFiles {
    Path open(String base) {
        return Path.of(base);
    }
}
"#,
    )
    .unwrap();

    let model = serde_json::json!({
        "version": 4,
        "build_system": "gradle",
        "modules": [{
            "id": ":mixed",
            "path": ".",
            "compiler": {"java_release": 17},
            "source_roots": [
                {"path": "src/main/kotlin", "kind": "source", "language": "kotlin"},
                {"path": "src/main/java", "kind": "source", "language": "java"}
            ],
            "compilations": [{
                "name": "main",
                "target_platform": "jvm",
                "source_roots": ["src/main/kotlin", "src/main/java"],
                "scopes": ["compile"],
                "java_release": 17,
                "java_home": java_home,
                "kotlin_compiler_args": ["-jvm-target", "1.8", "-Xjdk-release=1.8"]
            }]
        }]
    });
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    let _warnings = vlie_workspace::bootstrap_classpath(&mut db, &root);

    let errors_for = |target: &Path| {
        let file_id = report
            .files_indexed
            .iter()
            .copied()
            .find(|&id| vfs.file_path(id) == target)
            .expect("indexed source file");
        vlie_analysis::all_diagnostics(&db, db.lookup_file(file_id).unwrap())
            .iter()
            .filter(|d| d.kind.default_severity() == Severity::Error)
            .map(|d| (d.kind, d.args.first().map(ToString::to_string)))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        errors_for(&kt_path),
        [(DiagnosticKind::KUnresolvedReference, Some("of".to_string()))],
        "Kotlin with -Xjdk-release=1.8 must reject Path.of"
    );
    assert_eq!(
        errors_for(&java_path),
        [],
        "Java with --release 17 must still resolve Path.of"
    );
}

/// Regression: a bytecode declaration read by Kotlin must keep its Kotlin
/// platform when resolving nested supertypes (`Thread.Builder.OfVirtual`
/// extending `Thread.Builder`, where `Thread` exists at Java 8 but
/// `Thread.Builder` was added in Java 21) and generic supertype arguments
/// (`Runtime.Version` implementing `Comparable<Runtime.Version>`).
#[test]
fn kotlin_nested_supertype_absent_at_java_release_resolves_through_kotlin_platform() {
    use std::path::Path;
    use vlie_diagnostics::{DiagnosticKind, Severity};

    let Some(image) = vlie_binary_archives::detect_jdk()
        .path()
        .map(Path::to_path_buf)
    else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    if vlie_library_index::jdk_release_view(&image, 8).is_none() {
        vlie_test_support::lacks("JDK ct.sym for release 8", false);
        return;
    }
    let Some(java_home) = image
        .ancestors()
        .find(|dir| dir.join("release").is_file())
        .map(Path::to_path_buf)
    else {
        vlie_test_support::lacks("a JDK home with a release file", false);
        return;
    };
    if vlie_runtime::jdk_feature_version(&java_home).is_none_or(|v| v < 21) {
        vlie_test_support::lacks("JDK 21+ for Thread.ofVirtual()", false);
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("src/main/kotlin/h4")).unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();

    let kt_path = root.join("src/main/kotlin/h4/Virtual.kt");
    std::fs::write(
        &kt_path,
        r#"package h4
fun launch(r: Runnable): Thread = Thread.ofVirtual().start(r)
fun compareVersions(a: Runtime.Version, b: Runtime.Version): Int = a.compareTo(b)
fun broken(r: Runnable) = Thread.ofVirtual().missing(r)
"#,
    )
    .unwrap();

    let model = serde_json::json!({
        "version": 4,
        "build_system": "gradle",
        "modules": [{
            "id": ":virtual",
            "path": ".",
            "compiler": {"java_release": 8},
            "source_roots": [
                {"path": "src/main/kotlin", "kind": "source", "language": "kotlin"}
            ],
            "compilations": [{
                "name": "main",
                "target_platform": "jvm",
                "source_roots": ["src/main/kotlin"],
                "scopes": ["compile"],
                "java_release": 8,
                "java_home": java_home,
                "kotlin_compiler_args": ["-jvm-target", "1.8"]
            }]
        }]
    });
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    let _warnings = vlie_workspace::bootstrap_classpath(&mut db, &root);

    let file_id = report
        .files_indexed
        .iter()
        .copied()
        .find(|&id| vfs.file_path(id) == kt_path)
        .expect("indexed Kotlin file");
    let errors: Vec<_> = vlie_analysis::all_diagnostics(&db, db.lookup_file(file_id).unwrap())
        .iter()
        .filter(|d| d.kind.default_severity() == Severity::Error)
        .map(|d| (d.kind, d.args.first().map(ToString::to_string)))
        .collect();
    assert_eq!(
        errors,
        [(
            DiagnosticKind::KUnresolvedReference,
            Some("missing".to_string())
        )],
        "nested supertype Thread.Builder.start and Runtime.Version.compareTo must resolve under Kotlin's platform"
    );
}

/// A removed Kotlin toolchain yields a warning and falls back to the host
/// runtime image, which the classpath scan and model resolution agree on.
#[test]
fn kotlin_missing_java_home_release_falls_back_to_host_platform_in_pool() {
    use std::path::Path;
    use vlie_diagnostics::{DiagnosticKind, Severity};

    let Some(image) = vlie_binary_archives::detect_jdk()
        .path()
        .map(Path::to_path_buf)
    else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    if vlie_library_index::jdk_release_view(&image, 8).is_none() {
        vlie_test_support::lacks("JDK ct.sym for release 8", false);
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let missing_home = root.join("removed-jdk");
    std::fs::create_dir_all(root.join("src/main/kotlin/h4")).unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();

    let kt_path = root.join("src/main/kotlin/h4/Files.kt");
    std::fs::write(
        &kt_path,
        r#"package h4
import java.nio.file.Path
class Files(val base: Path) {
    constructor(base: String) : this(Path.of(base))
    fun missing(base: String) = Path.missing(base)
}
"#,
    )
    .unwrap();

    let model = serde_json::json!({
        "version": 4,
        "build_system": "gradle",
        "modules": [{
            "id": ":moved-jdk",
            "path": ".",
            "compiler": {"java_release": 8},
            "source_roots": [
                {"path": "src/main/kotlin", "kind": "source", "language": "kotlin"}
            ],
            "compilations": [{
                "name": "main",
                "target_platform": "jvm",
                "source_roots": ["src/main/kotlin"],
                "scopes": ["compile"],
                "java_release": 8,
                "java_home": missing_home,
                "kotlin_compiler_args": ["-jvm-target", "1.8"]
            }]
        }]
    });
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    let warnings = vlie_workspace::bootstrap_classpath(&mut db, &root);
    let [vlie_workspace::ClasspathWarning::UnreadableToolchain(warning)] = warnings.as_slice()
    else {
        panic!("one warning for the removed Kotlin toolchain, got {warnings:?}");
    };
    assert_eq!(warning.home, missing_home);
    assert!(warning.reason.contains("lib/modules"), "{warning}");
    assert!(warning.to_string().contains("vlie sync --resync"));

    let table = db.file_compilations().expect("compilations");
    let compilation = table
        .compilations(&db)
        .values()
        .next()
        .expect("main compilation");
    assert_eq!(
        compilation
            .kotlin_platform
            .as_ref()
            .map(|p| (&p.path, p.release)),
        Some((&image, None))
    );
    assert!(
        db.classpath()
            .unwrap()
            .jars(&db)
            .iter()
            .any(|jar| { jar.path == image && jar.release.is_none() })
    );

    let file_id = report
        .files_indexed
        .iter()
        .copied()
        .find(|&id| vfs.file_path(id) == kt_path)
        .expect("indexed Kotlin file");
    let errors: Vec<_> = vlie_analysis::all_diagnostics(&db, db.lookup_file(file_id).unwrap())
        .iter()
        .filter(|d| d.kind.default_severity() == Severity::Error)
        .map(|d| (d.kind, d.args.first().map(ToString::to_string)))
        .collect();
    assert_eq!(
        errors,
        [(
            DiagnosticKind::KUnresolvedReference,
            Some("missing".to_string())
        )],
        "removed java_home must still place the host JDK image in the pool for Kotlin"
    );
}

/// A Kotlin compilation whose `java_home` names a toolchain JDK of a different
/// feature version than the host (such as JDK 11 beside a JDK 25 host) reads
/// that toolchain's runtime image when `compileJava` sets `--release 8`.
#[test]
fn kotlin_alternate_toolchain_jdk_resolves_api_above_java_release() {
    use std::path::{Path, PathBuf};
    use vlie_diagnostics::{DiagnosticKind, Severity};

    let Some(host_image) = vlie_binary_archives::detect_jdk()
        .path()
        .map(Path::to_path_buf)
    else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    if vlie_library_index::jdk_release_view(&host_image, 8).is_none() {
        vlie_test_support::lacks("JDK ct.sym for release 8", false);
        return;
    }
    let Some(host_home) = host_image
        .ancestors()
        .find(|dir| dir.join("release").is_file())
        .map(Path::to_path_buf)
    else {
        vlie_test_support::lacks("a JDK home with a release file", false);
        return;
    };
    let Some(host_feature) = vlie_runtime::jdk_feature_version(&host_home) else {
        vlie_test_support::lacks("host JDK feature version", false);
        return;
    };

    let mut candidates: Vec<PathBuf> = [
        "VLIE_TEST_JDK_11",
        "VLIE_TEST_JDK_17",
        "VLIE_TEST_JDK_21",
        "VLIE_TEST_JDK_27",
    ]
    .into_iter()
    .filter_map(std::env::var_os)
    .map(PathBuf::from)
    .collect();
    if let Some(parent) = host_home.parent()
        && let Ok(entries) = std::fs::read_dir(parent)
    {
        for entry in entries.flatten() {
            candidates.push(entry.path());
        }
    }
    let Some(toolchain_home) = candidates.into_iter().find(|path| {
        vlie_runtime::jdk_feature_version(path)
            .is_some_and(|feature| feature >= 11 && feature != host_feature)
            && vlie_binary_archives::jdk_at(path).path().is_some()
    }) else {
        vlie_test_support::lacks("an alternate JDK 11+ toolchain beside JAVA_HOME", false);
        return;
    };
    let expected_image = vlie_binary_archives::jdk_at(&toolchain_home)
        .path()
        .unwrap()
        .to_path_buf();

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("src/main/kotlin/h4")).unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();

    let kt_path = root.join("src/main/kotlin/h4/Files.kt");
    std::fs::write(
        &kt_path,
        r#"package h4
import java.nio.file.Path
class Files(val base: Path) {
    constructor(base: String) : this(Path.of(base))
    fun missing(base: String) = Path.missing(base)
}
"#,
    )
    .unwrap();

    let model = serde_json::json!({
        "version": 4,
        "build_system": "gradle",
        "modules": [{
            "id": ":hoplite-core",
            "path": ".",
            "compiler": {"java_release": 8},
            "source_roots": [
                {"path": "src/main/kotlin", "kind": "source", "language": "kotlin"}
            ],
            "compilations": [{
                "name": "main",
                "target_platform": "jvm",
                "source_roots": ["src/main/kotlin"],
                "scopes": ["compile"],
                "java_release": 8,
                "java_home": toolchain_home,
                "kotlin_compiler_args": ["-jvm-target", "1.8"]
            }]
        }]
    });
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    let _warnings = vlie_workspace::bootstrap_classpath(&mut db, &root);

    let table = db.file_compilations().expect("compilations");
    let comp = table
        .compilations(&db)
        .values()
        .next()
        .expect("main compilation");
    assert_eq!(
        comp.kotlin_platform.as_ref().map(|p| (&p.path, p.release)),
        Some((&expected_image, None)),
        "Kotlin must select the alternate toolchain's runtime image"
    );

    let file_id = report
        .files_indexed
        .iter()
        .copied()
        .find(|&id| vfs.file_path(id) == kt_path)
        .expect("indexed Kotlin file");
    let errors: Vec<_> = vlie_analysis::all_diagnostics(&db, db.lookup_file(file_id).unwrap())
        .iter()
        .filter(|d| d.kind.default_severity() == Severity::Error)
        .map(|d| (d.kind, d.args.first().map(ToString::to_string)))
        .collect();
    assert_eq!(
        errors,
        [(
            DiagnosticKind::KUnresolvedReference,
            Some("missing".to_string())
        )],
        "Kotlin on an alternate JDK 11+ toolchain must resolve Path.of even when java_release is 8"
    );
}

/// The same generated source is compiled once with main and again with test.
/// The test compilation reads its own declarations of that physical source.
/// Kotlinc 2.4.20 accepts compiling Shared.kt and Use.kt together with the
/// first compilation of Shared.kt on the classpath.
#[test]
fn shared_generated_source_on_test_classpath_is_seen_once() {
    use vlie_diagnostics::{DiagnosticKind, Severity};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for path in ["generated", "test", ".vlie"] {
        std::fs::create_dir(root.join(path)).unwrap();
    }
    std::fs::write(
        root.join("generated/Shared.kt"),
        "package p\nclass Shared\nval Shared.label: String get() = \"shared\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("test/Use.kt"),
        "package q\nimport p.Shared\nimport p.label\nfun use() = Shared().label\n",
    )
    .unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{
        "version":4,"build_system":"gradle","modules":[{"id":"app","path":".",
        "source_roots":[{"path":"generated","kind":"source","language":"kotlin","generated":true},
                        {"path":"test","kind":"test","language":"kotlin"}],
        "compilations":[
            {"name":"main","source_roots":["generated"],"scopes":["compile"]},
            {"name":"test","source_roots":["generated","test"],"scopes":["test"],
             "depends_on":["main"],"friend_compilations":["main"]}]}]}"#,
    )
    .unwrap();
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    let table = db.file_compilations().unwrap();
    assert_eq!(table.by_file(&db).len(), 3);
    for file in report.files_indexed {
        let diagnostics = vlie_analysis::all_diagnostics(&db, db.lookup_file(file).unwrap());
        let errors: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.kind.default_severity() == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "{file:?}: {errors:?}");
    }

    // Kotlinc 2.4.20 rejects the genuinely distinct declarations compiled
    // together in test. Their named import remains ambiguous in Vlie.
    std::fs::write(
        root.join("test/Other.kt"),
        "package p\nclass Shared { val value = 0 }\n",
    )
    .unwrap();
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    let user = report
        .files_indexed
        .iter()
        .filter_map(|&file| db.lookup_file(file))
        .find(|source| source.path(&db).ends_with("Use.kt"))
        .unwrap();
    let diagnostics = vlie_analysis::all_diagnostics(&db, user);
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.kind == DiagnosticKind::KAmbiguousImport)
    );
}

/// An Android Gradle library module's `test` and `androidTest` compilations
/// read `internal` objects and extension properties of `main` without
/// `K04004`, `K04002`, or `K06004`, while `main` cannot read test internals.
#[test]
fn android_library_test_and_android_test_read_main_internals() {
    use vlie_diagnostics::{DiagnosticKind, Severity};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for path in [
        "src/main/java/example",
        "src/test/java/example",
        "src/androidTest/java/example",
        ".vlie",
    ] {
        std::fs::create_dir_all(root.join(path)).unwrap();
    }
    std::fs::write(
        root.join("src/main/java/example/Db.kt"),
        "package example\n\
         internal object LeaksDbHelper { const val VERSION = 1 }\n\
         internal val String.isOutOfMemory: Boolean get() = true\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/test/java/example/DbUnitTest.kt"),
        "package example\n\
         internal object UnitOnly\n\
         fun testUnit(): Boolean { val v = LeaksDbHelper.VERSION; return v == 1 && \"\".isOutOfMemory }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/androidTest/java/example/DbTest.kt"),
        "package example\n\
         internal object AndroidOnly\n\
         fun testAndroid(): Boolean { val v = LeaksDbHelper.VERSION; return v == 1 && \"\".isOutOfMemory }\n",
    )
    .unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{
        "version":4,"build_system":"gradle","modules":[{"id":":android-lib","path":".",
        "source_roots":[
            {"path":"src/main/java","kind":"source","language":"java"},
            {"path":"src/test/java","kind":"test","language":"java"},
            {"path":"src/androidTest/java","kind":"test","language":"java"}
        ],
        "compilations":[
            {"name":"main","source_roots":["src/main/java"],"scopes":["compile"],"target_platform":"android"},
            {"name":"test","source_roots":["src/test/java"],"scopes":["test"],"depends_on":["main"],"friend_compilations":["main"],"target_platform":"android"},
            {"name":"androidTest","source_roots":["src/androidTest/java"],"scopes":["test"],"depends_on":["main"],"friend_compilations":["main"],"target_platform":"android"}
        ]}]}"#,
    )
    .unwrap();

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    for file in report.files_indexed {
        let source = db.lookup_file(file).unwrap();
        let diagnostics = vlie_analysis::all_diagnostics(&db, source);
        let errors: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.kind.default_severity() == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "{}: {errors:?}", source.path(&db));
    }

    // Sibling check: main does not gain access to test or androidTest internals.
    std::fs::write(
        root.join("src/main/java/example/Db.kt"),
        "package example\n\
         internal object LeaksDbHelper { const val VERSION = 1 }\n\
         internal val String.isOutOfMemory: Boolean get() = true\n\
         fun leakUnit() = UnitOnly\n\
         fun leakAndroid() = AndroidOnly\n",
    )
    .unwrap();
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    let main_file = report
        .files_indexed
        .iter()
        .filter_map(|&file| db.lookup_file(file))
        .find(|source| source.path(&db).ends_with("Db.kt"))
        .unwrap();
    let diagnostics = vlie_analysis::all_diagnostics(&db, main_file);
    let unresolved: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.kind == DiagnosticKind::KUnresolvedReference)
        .collect();
    assert_eq!(
        unresolved.len(),
        2,
        "expected KUnresolvedReference for both UnitOnly and AndroidOnly: {diagnostics:?}"
    );
}

/// Cross-module custom test artifact compilation edges resolve in both Kotlin
/// `integrationTest` and Java `test` consumers, while `main` without that edge
/// cannot see the producer's test declarations (#3308).
#[test]
fn cross_module_custom_test_artifact_resolves_in_kotlin_and_java_consumers() {
    use vlie_diagnostics::{DiagnosticKind, Severity};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for path in [
        "driver-sync/src/test/functional/com/mongodb/client/unified",
        "driver-kotlin-sync/src/main/kotlin",
        "driver-kotlin-sync/src/integrationTest/kotlin",
        "driver-reactive-streams/src/test/java",
        ".vlie",
    ] {
        std::fs::create_dir_all(root.join(path)).unwrap();
    }
    std::fs::write(
        root.join("driver-sync/src/test/functional/com/mongodb/client/Fixture.java"),
        "package com.mongodb.client;\n\
         public class Fixture { public static int defaultId() { return 1; } }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("driver-sync/src/test/functional/com/mongodb/client/unified/UnifiedTest.java"),
        "package com.mongodb.client.unified;\n\
         public abstract class UnifiedTest {}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("driver-kotlin-sync/src/main/kotlin/Main.kt"),
        "package k\nclass Main\n",
    )
    .unwrap();
    std::fs::write(
        root.join("driver-kotlin-sync/src/integrationTest/kotlin/SmokeTests.kt"),
        "package k\n\
         import com.mongodb.client.Fixture\n\
         import com.mongodb.client.unified.UnifiedTest as JavaUnifiedTest\n\
         class KtUnifiedTest : JavaUnifiedTest()\n\
         fun smoke() = Fixture.defaultId()\n",
    )
    .unwrap();
    std::fs::write(
        root.join("driver-reactive-streams/src/test/java/MongoFixture.java"),
        "import com.mongodb.client.Fixture;\n\
         public class MongoFixture { public int id() { return Fixture.defaultId(); } }\n",
    )
    .unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{
        "version":4,"build_system":"gradle","modules":[
            {"id":":driver-sync","path":"driver-sync",
             "source_roots":[{"path":"driver-sync/src/test/functional","kind":"test","language":"java"}],
             "compilations":[{"name":"test","source_roots":["driver-sync/src/test/functional"],"scopes":["test"]}]},
            {"id":":driver-kotlin-sync","path":"driver-kotlin-sync",
             "source_roots":[
                {"path":"driver-kotlin-sync/src/main/kotlin","kind":"source","language":"kotlin"},
                {"path":"driver-kotlin-sync/src/integrationTest/kotlin","kind":"test","language":"kotlin"}
             ],
             "module_deps":[{"id":":driver-sync","scope":"integrationTest","exported":false,"compilation":"test"}],
             "compilations":[
                {"name":"main","source_roots":["driver-kotlin-sync/src/main/kotlin"],"scopes":["compile"]},
                {"name":"integrationTest","source_roots":["driver-kotlin-sync/src/integrationTest/kotlin"],"scopes":["integrationTest"],
                 "classpath":[{"module":":driver-sync","compilation":"test"}]}
             ]},
            {"id":":driver-reactive-streams","path":"driver-reactive-streams",
             "source_roots":[{"path":"driver-reactive-streams/src/test/java","kind":"test","language":"java"}],
             "module_deps":[{"id":":driver-sync","scope":"test","exported":false,"compilation":"test"}],
             "compilations":[
                {"name":"test","source_roots":["driver-reactive-streams/src/test/java"],"scopes":["test"],
                 "classpath":[{"module":":driver-sync","compilation":"test"}]}
             ]}
        ]}"#,
    )
    .unwrap();

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    for file in report.files_indexed {
        let source = db.lookup_file(file).unwrap();
        let diagnostics = vlie_analysis::all_diagnostics(&db, source);
        let errors: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.kind.default_severity() == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "{}: {errors:?}", source.path(&db));
    }

    // Sibling check: main does not depend on :driver-sync's test compilation.
    std::fs::write(
        root.join("driver-kotlin-sync/src/main/kotlin/Main.kt"),
        "package k\nimport com.mongodb.client.Fixture\nfun leak() = Fixture.defaultId()\n",
    )
    .unwrap();
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    let main_file = report
        .files_indexed
        .iter()
        .filter_map(|&file| db.lookup_file(file))
        .find(|source| source.path(&db).ends_with("Main.kt"))
        .unwrap();
    let diagnostics = vlie_analysis::all_diagnostics(&db, main_file);
    assert!(
        diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::KUnresolvedImport),
        "expected KUnresolvedImport when main references producer test artifact without dependency: {diagnostics:?}"
    );
}

/// A Gradle-synced model where `sourceSets.main.java.srcDirs` and
/// `sourceSets.test.java.srcDirs` both list `src/test/generated/kotlin` emits
/// duplicate `language: "java"` root entries and lists the root on both `main`
/// and `test`. Each physical file is seen once by `test` (no `K03007`), while
/// a distinct duplicate class in `test` still reports `K03007` (#3312).
#[test]
fn gradle_synced_shared_generated_root_avoids_k03007_in_test() {
    use vlie_diagnostics::{DiagnosticKind, Severity};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for path in [
        "misk-jooq/src/test/generated/kotlin/misk/jooq/testgen/tables",
        "misk-jooq/src/test/java/misk/jooq",
        ".vlie",
    ] {
        std::fs::create_dir_all(root.join(path)).unwrap();
    }
    std::fs::write(
        root.join("misk-jooq/src/test/generated/kotlin/misk/jooq/testgen/tables/Movie.kt"),
        "package misk.jooq.testgen.tables\nclass Movie\n",
    )
    .unwrap();
    std::fs::write(
        root.join("misk-jooq/src/test/generated/kotlin/misk/jooq/testgen/Tables.kt"),
        "package misk.jooq.testgen\n\
         import misk.jooq.testgen.tables.Movie\n\
         val MOVIE = Movie()\n",
    )
    .unwrap();
    std::fs::write(
        root.join("misk-jooq/src/test/java/misk/jooq/JooqTransacterTest.kt"),
        "package misk.jooq\n\
         import misk.jooq.testgen.tables.Movie\n\
         fun useMovie() = Movie()\n",
    )
    .unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{
        "version":4,"build_system":"gradle","modules":[{"id":":misk-jooq","path":"misk-jooq",
        "source_roots":[
            {"path":"misk-jooq/src/test/generated/kotlin","kind":"source","language":"java","generated":false},
            {"path":"misk-jooq/src/test/generated/kotlin","kind":"test","language":"java","generated":false},
            {"path":"misk-jooq/src/test/java","kind":"test","language":"java","generated":false}
        ],
        "compilations":[
            {"name":"main","source_roots":["misk-jooq/src/test/generated/kotlin"],"scopes":["compile"]},
            {"name":"test","source_roots":["misk-jooq/src/test/generated/kotlin","misk-jooq/src/test/java"],"scopes":["test"],
             "depends_on":["main"],"friend_compilations":["main"]}
        ]}]}"#,
    )
    .unwrap();

    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    for file in report.files_indexed {
        let source = db.lookup_file(file).unwrap();
        let diagnostics = vlie_analysis::all_diagnostics(&db, source);
        let errors: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.kind.default_severity() == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "{}: {errors:?}", source.path(&db));
    }

    // Near miss: a genuinely distinct file declaring the same class in test
    // still triggers K03007 (AmbiguousImport).
    std::fs::write(
        root.join("misk-jooq/src/test/java/misk/jooq/DuplicateMovie.kt"),
        "package misk.jooq.testgen.tables\nclass Movie { val id = 0 }\n",
    )
    .unwrap();
    let mut db = VlieDatabase::default();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, &root);
    let user = report
        .files_indexed
        .iter()
        .filter_map(|&file| db.lookup_file(file))
        .find(|source| source.path(&db).ends_with("JooqTransacterTest.kt"))
        .unwrap();
    let diagnostics = vlie_analysis::all_diagnostics(&db, user);
    assert!(
        diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::KAmbiguousImport),
        "expected K03007 for genuinely duplicate declaration: {diagnostics:?}"
    );
}

/// The recorded Kotlin output can also occur in a compilation's archive
/// list. Its source declarations have one identity throughout the workspace.
#[test]
fn modeled_kotlin_output_does_not_repeat_source_callables() {
    use vlie_diagnostics::Severity;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let output = root.join("lib/build/classes/kotlin/main");
    let source_dir = root.join("lib/src");
    let caller_dir = root.join("app/src");
    for path in [&output, &source_dir, &caller_dir, &root.join(".vlie")] {
        std::fs::create_dir_all(path).unwrap();
    }
    let archive = std::fs::File::open(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-binary-library-tests/tests/fixtures/kotlin-callables.jar"),
    )
    .unwrap();
    zip::ZipArchive::new(archive)
        .unwrap()
        .extract(&output)
        .unwrap();
    std::fs::write(
        source_dir.join("Callables.kt"),
        r#"package lib.calls
fun launch(count: Int): Int = count
val version: String = "1"
fun String.shout(): String = this
class Box<T>(val item: T)
"#,
    )
    .unwrap();
    std::fs::write(
        source_dir.join("Use.kt"),
        r#"package lib.calls
fun use(): Int = launch(1)
fun extension(): String = "hello".shout()
fun String.forward(): String = shout()
fun property(): String = version
fun constructor(): Box<Int> = Box(1)
"#,
    )
    .unwrap();
    std::fs::write(
        caller_dir.join("Use.kt"),
        r#"package app
import lib.calls.launch
import lib.calls.version
import lib.calls.shout
import lib.calls.Box
fun use(): Int = launch(1)
fun qualified(): Int = lib.calls.launch(1)
fun extension(): String = "hello".shout()
fun String.forward(): String = shout()
fun property(): String = version
fun constructor(): Box<Int> = Box(1)
"#,
    )
    .unwrap();
    let model = serde_json::json!({
        "version": 4, "build_system": "gradle",
        "jar_pool": [{"id": "output", "group": "", "artifact": "", "version": "", "path": output}],
        "modules": [
            {"id": "lib", "path": "lib",
                "source_roots": [{"path": "lib/src", "kind": "source", "language": "kotlin"}],
                "dependency_refs": [{"ref": 0, "scope": "compile"}],
                "compilations": [{"name": "main", "source_roots": ["lib/src"], "scopes": ["compile"],
                    "classpath": [{"ref": 0}], "other_outputs": [{"compiler": "kotlinc", "path": output}]}]},
            {"id": "app", "path": "app",
                "source_roots": [{"path": "app/src", "kind": "source", "language": "kotlin"}],
                "dependency_refs": [{"ref": 0, "scope": "compile"}],
                "module_deps": [{"id": "lib", "scope": "compile", "exported": false}],
                "compilations": [{"name": "main", "source_roots": ["app/src"], "scopes": ["compile"],
                    "classpath": [{"module": "lib", "compilation": "main"}, {"ref": 0}]}]}
        ]
    });
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    let mut db = VlieDatabase::default();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut Vfs::new(), &root);
    let _warnings = vlie_workspace::bootstrap_classpath(&mut db, &root);
    let errors: Vec<_> = report
        .files_indexed
        .iter()
        .filter_map(|&file| db.lookup_file(file))
        .flat_map(|source| {
            vlie_analysis::all_diagnostics(&db, source)
                .iter()
                .filter(|diagnostic| diagnostic.kind.default_severity() == Severity::Error)
                .map(|diagnostic| (source.path(&db).clone(), diagnostic.clone()))
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
}
