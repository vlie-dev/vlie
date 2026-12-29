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
