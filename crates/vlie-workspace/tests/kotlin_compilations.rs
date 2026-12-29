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

/// The common test compilation uses both components of its selected test
/// metadata dependency under the Kotlin 2.1 visibility rule. Native and JVM
/// resolve the root module; JS and Wasm resolve separate test modules.
#[test]
fn common_test_reads_annotation_and_assertion_components() {
    use vlie_common::{DiagnosticKind, Severity};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    // The fixture contains metadata compiled from the two sources in
    // fixtures/kmp/test-metadata with KotlinMetadataCompiler -Xmetadata-klib.
    // Like kotlin-test 2.1.21-all.jar, it declares commonMain in its
    // project structure but contains only the two more specific components.
    let dependency = root.join("fixture-test-all.jar");
    std::fs::write(
        &dependency,
        include_bytes!("fixtures/kmp/fixture-test-all.jar"),
    )
    .unwrap();
    let stdlib = root.join("common.klib");
    std::fs::write(
        &stdlib,
        include_bytes!("../../vlie-stubs/tests/fixtures/common.klib"),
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
    use vlie_common::{DiagnosticKind, Severity};

    let Some(image) = vlie_stubs::detect_jdk().path().map(Path::to_path_buf) else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    if vlie_stubs::jdk_release_view(&image, 8).is_none() {
        vlie_common::testing::lacks("JDK ct.sym for release 8", false);
        return;
    }
    let Some(java_home) = image
        .ancestors()
        .find(|dir| dir.join("release").is_file())
        .map(Path::to_path_buf)
    else {
        vlie_common::testing::lacks("a JDK home with a release file", false);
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
                .into_iter()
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
    use vlie_common::{DiagnosticKind, Severity};

    let Some(image) = vlie_stubs::detect_jdk().path().map(Path::to_path_buf) else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    if vlie_stubs::jdk_release_view(&image, 8).is_none()
        || vlie_stubs::jdk_release_view(&image, 17).is_none()
    {
        vlie_common::testing::lacks("JDK ct.sym for releases 8 and 17", false);
        return;
    }
    let Some(java_home) = image
        .ancestors()
        .find(|dir| dir.join("release").is_file())
        .map(Path::to_path_buf)
    else {
        vlie_common::testing::lacks("a JDK home with a release file", false);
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
            .into_iter()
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
