// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::{TargetPlatform, KmpMetadataVisibility};
use vlie_project_model::{ClasspathItem, CompilationConfig, ModuleConfig, ProjectConfig};
use vlie_workspace::kmp_metadata::*;

fn source_set(name: &str, target: TargetPlatform, parents: &[&str]) -> CompilationConfig {
    CompilationConfig {
        name: name.to_owned(),
        target_platform: target,
        kmp_depends_on: parents.iter().map(|p| (*p).to_owned()).collect(),
        ..CompilationConfig::default()
    }
}

/// The default source set of a target compilation.
fn compilation(name: &str, target: TargetPlatform, parents: &[&str]) -> CompilationConfig {
    CompilationConfig {
        kmp_default_source_set: true,
        ..source_set(name, target, parents)
    }
}

fn names(platforms: &[&CompilationConfig]) -> Vec<String> {
    platforms.iter().map(|c| c.name.clone()).collect()
}

/// The source sets and edges the Kotlin Gradle plugin creates for an
/// `androidTarget()` beside jvm, js and wasmJs targets: each of the
/// Android compilations' source sets, `androidMain` among them,
/// depends on `commonMain` or `commonTest` directly, and only the
/// compilations' default source sets compile anything.
fn android_build() -> Vec<CompilationConfig> {
    use TargetPlatform::{Android, Common, Js, Jvm, Wasm};
    vec![
        source_set("commonMain", Common, &[]),
        source_set("commonTest", Common, &[]),
        source_set("webMain", Common, &["commonMain"]),
        compilation("jvmMain", Jvm, &["commonMain"]),
        compilation("jvmTest", Jvm, &["commonTest"]),
        source_set("androidMain", Android, &["commonMain"]),
        compilation("androidDebug", Android, &["commonMain"]),
        compilation("androidRelease", Android, &["commonMain"]),
        source_set("androidUnitTest", Android, &["commonTest"]),
        compilation("androidUnitTestDebug", Android, &["commonTest"]),
        compilation("jsMain", Js, &["webMain"]),
        compilation("wasmJsMain", Wasm, &["webMain"]),
    ]
}

#[test]
fn a_shared_source_set_is_compiled_by_the_target_compilations_under_it() {
    let build = android_build();
    let named = |name: &str| build.iter().find(|c| c.name == name).unwrap();
    assert_eq!(
        names(&depending_platforms(&build, named("commonMain"))),
        [
            "jvmMain",
            "androidDebug",
            "androidRelease",
            "jsMain",
            "wasmJsMain"
        ]
    );
    assert_eq!(
        names(&depending_platforms(&build, named("commonTest"))),
        ["jvmTest", "androidUnitTestDebug"]
    );
    assert_eq!(
        names(&depending_platforms(&build, named("webMain"))),
        ["jsMain", "wasmJsMain"]
    );
}

/// A refinement cycle, which the project model rejects, ends the walk.
#[test]
fn a_refinement_cycle_ends_the_walk() {
    let compilations = [
        source_set("a", TargetPlatform::Common, &["b"]),
        source_set("b", TargetPlatform::Common, &["a"]),
        compilation("jvmMain", TargetPlatform::Jvm, &["a"]),
        source_set("other", TargetPlatform::Common, &[]),
    ];
    assert_eq!(
        names(&depending_platforms(&compilations, &compilations[1])),
        ["jvmMain"]
    );
    assert!(depending_platforms(&compilations, &compilations[3]).is_empty());
}

/// kotlin-test's composite metadata, as `vlie-metadata-kotlin` reads it.
fn kotlin_test() -> vlie_binary_archives::ProjectStructure {
    vlie_binary_archives::ProjectStructure::parse(
        br#"{"projectStructure":{"variants":[
          {"name":"jvmApiElements","sourceSet":["assertionsCommonMain","commonMain","annotationsCommonMain"]},
          {"name":"jvmJUnitApiElements","sourceSet":["annotationsCommonMain","commonMain"]},
          {"name":"jsApiElements","sourceSet":["assertionsCommonMain","commonMain","annotationsCommonMain"]}],
          "sourceSets":[{"name":"annotationsCommonMain","dependsOn":["commonMain"]},
          {"name":"assertionsCommonMain","dependsOn":["commonMain"]},{"name":"commonMain","dependsOn":[]}]}}"#,
    )
    .unwrap()
}

/// An Android unit test compilation whose classpath the build couldn't
/// resolve records no variants, and `commonTest` still reads
/// kotlin-test's assertions through the jvm test compilation.
#[test]
fn an_unresolved_android_compilation_leaves_the_recorded_platforms_to_decide() {
    let mut build = android_build();
    for c in &mut build {
        if c.name == "jvmTest" {
            c.kmp_variants = Some(BTreeMap::from([(
                "org.jetbrains.kotlin:kotlin-test".to_owned(),
                vec![
                    "jvmApiElements".to_owned(),
                    "jvmJUnitApiElements".to_owned(),
                ],
            )]));
        }
    }
    let empty_config: ProjectConfig =
        serde_json::from_value(serde_json::json!({"version": 2, "modules": []})).unwrap();
    let empty_module: ModuleConfig = serde_json::from_value(serde_json::json!({
        "id": "",
        "source_roots": [],
        "compilations": []
    }))
    .unwrap();
    let consumer = build.iter().find(|c| c.name == "commonTest").unwrap();
    let platforms = depending_platforms(&build, consumer);
    assert_eq!(platforms.len(), 2);
    let mut composites = CompositeArchives::default();
    let mut concrete_cache = FxHashMap::default();
    let mut visible = library_source_sets(
        &empty_config,
        &empty_module,
        &kotlin_test(),
        &platforms,
        Some((
            "org.jetbrains.kotlin",
            "kotlin-test",
            "org.jetbrains.kotlin:kotlin-test",
        )),
        KmpMetadataVisibility::AllPlatforms,
        &mut composites,
        &mut concrete_cache,
    );
    visible.sort();
    assert_eq!(
        visible,
        [
            "annotationsCommonMain",
            "assertionsCommonMain",
            "commonMain"
        ]
    );
}

/// A library with a target named `native` can still be genuinely absent
/// from a different native platform. The consuming rule decides whether
/// its JVM-only resolution contributes shared metadata.
#[test]
fn omitted_platforms_obey_the_consuming_visibility_rule() {
    let structure = vlie_binary_archives::ProjectStructure::parse(
        br#"{"projectStructure":{"variants":[
          {"name":"jvmApiElements","sourceSet":["commonMain","sharedMain"]},
          {"name":"nativeApiElements","sourceSet":["commonMain"]}],
          "sourceSets":[{"name":"commonMain"},
          {"name":"sharedMain","dependsOn":["commonMain"]}]}}"#,
    )
    .unwrap();
    let library = "fixture:library";
    let mut jvm = compilation("jvmMain", TargetPlatform::Jvm, &["commonMain"]);
    jvm.kmp_variants = Some(BTreeMap::from([(
        library.to_owned(),
        vec!["jvmApiElements".to_owned()],
    )]));
    let mut native = compilation("iosArm64Main", TargetPlatform::Native, &["commonMain"]);
    native.kmp_variants = Some(BTreeMap::new());
    let empty_config: ProjectConfig =
        serde_json::from_value(serde_json::json!({"version": 2, "modules": []})).unwrap();
    let empty_module: ModuleConfig = serde_json::from_value(serde_json::json!({
        "id": "",
        "source_roots": [],
        "compilations": []
    }))
    .unwrap();
    let mut composites = CompositeArchives::default();
    let mut concrete_cache = FxHashMap::default();
    assert_eq!(
        library_source_sets(
            &empty_config,
            &empty_module,
            &structure,
            &[&jvm, &native],
            Some(("fixture", "library", library)),
            KmpMetadataVisibility::ResolvedPlatforms,
            &mut composites,
            &mut concrete_cache,
        ),
        ["sharedMain", "commonMain"]
    );
    assert!(
        library_source_sets(
            &empty_config,
            &empty_module,
            &structure,
            &[&jvm, &native],
            Some(("fixture", "library", library)),
            KmpMetadataVisibility::AllPlatforms,
            &mut composites,
            &mut concrete_cache,
        )
        .is_empty()
    );
    assert!(
        library_source_sets(
            &empty_config,
            &empty_module,
            &structure,
            &[&native],
            Some(("fixture", "library", library)),
            KmpMetadataVisibility::ResolvedPlatforms,
            &mut composites,
            &mut concrete_cache,
        )
        .is_empty()
    );
}

/// The source sets the Kotlin Gradle plugin itself transformed for each
/// metadata compilation of a recorded build, which a fixture holds as
/// names: the compilations `vlie sync` wrote for the build, the
/// structure metadata of each composite library on their classpaths,
/// with the source sets each holds a klib of, and, per metadata
/// compilation and library, the source sets the plugin's own transform
/// handed to its compile task. The plugin hands over no source set the
/// archive holds no klib of, and the classpath has no entry for one.
fn matches_gradle(fixture: &str) {
    let build: serde_json::Value = serde_json::from_str(fixture).expect("a recorded build");
    let structure = |id: &str| {
        let document = serde_json::to_vec(&build["libraries"][id]).expect("a structure");
        vlie_binary_archives::ProjectStructure::parse(&document).expect("a structure")
    };
    let mut checked = 0;
    let mut mismatches = Vec::new();
    let empty_config: ProjectConfig =
        serde_json::from_value(serde_json::json!({"version": 2, "modules": []})).unwrap();
    let empty_module: ModuleConfig = serde_json::from_value(serde_json::json!({
        "id": "",
        "source_roots": [],
        "compilations": []
    }))
    .unwrap();
    for module in build["modules"].as_array().expect("modules") {
        let recorded = module["compilations"].as_array().expect("compilations");
        let compilations: Vec<CompilationConfig> = recorded
            .iter()
            .map(|c| serde_json::from_value(c.clone()).expect("a compilation"))
            .collect();
        for (raw, compilation) in recorded.iter().zip(&compilations) {
            let Some(gradle) = raw["gradle"].as_object() else {
                continue;
            };
            let platforms = depending_platforms(&compilations, compilation);
            for id in raw["composites"].as_array().expect("composites") {
                let id = id.as_str().expect("a library id");
                let library = id.rsplit_once(':').map_or(id, |(library, _)| library);
                let archived = &build["libraries"][id]["archived"];
                let archived = |set: &SmolStr| {
                    archived
                        .as_array()
                        .expect("archived source sets")
                        .iter()
                        .any(|a| a.as_str() == Some(set.as_str()))
                };
                let mut composites = CompositeArchives::default();
                let mut concrete_cache = FxHashMap::default();
                let (group, artifact) = library.split_once(':').unwrap_or((library, ""));
                let mut ours: Vec<SmolStr> = library_source_sets(
                    &empty_config,
                    &empty_module,
                    &structure(id),
                    &platforms,
                    Some((group, artifact, library)),
                    compilation.kmp_metadata_visibility.unwrap_or_default(),
                    &mut composites,
                    &mut concrete_cache,
                );
                ours.retain(archived);
                ours.sort();
                let theirs: Vec<SmolStr> = gradle[library]
                    .as_array()
                    .expect("source sets")
                    .iter()
                    .map(|s| SmolStr::new(s.as_str().expect("a source set")))
                    .collect();
                checked += 1;
                if ours != theirs {
                    mismatches.push(format!(
                        "{} {} {library}: ours {ours:?}, Gradle {theirs:?}",
                        module["id"], compilation.name
                    ));
                }
            }
        }
    }
    assert!(checked > 0);
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

/// Decompose, a Kotlin Multiplatform library with Android, JVM, js,
/// wasm and native targets and intermediate source sets such as
/// `nonWebMain` and `nonAndroidMain`.
#[test]
fn a_recorded_build_sees_what_its_gradle_build_transforms() {
    matches_gradle(include_str!(
        "../fixtures/kmp/decompose.json"
    ));
}

/// A Kotlin 2.1.21 JVM/JS build declares the common test dependency
/// through the legacy test modules. JS resolves kotlin-test-js, while
/// JVM resolves the root test module. The plugin's own common-test
/// transform still selects both components of the root metadata archive.
#[test]
fn kotlin_21_sees_what_its_gradle_build_transforms() {
    matches_gradle(include_str!(
        "../fixtures/kmp/kotlin-2.1.21.json"
    ));
}

/// Haze, a Compose Multiplatform library whose source sets include
/// `skikoMain` and `webMain`, and whose sample adds a `kameraMain`.
#[test]
fn a_compose_build_sees_what_its_gradle_build_transforms() {
    matches_gradle(include_str!(
        "../fixtures/kmp/haze.json"
    ));
}

/// When a JVM compilation resolves a plain Java/POM artifact of a
/// composite library (such as `org.jetbrains:annotations:23.0.0`, whose
/// Gradle variant has no `org.jetbrains.kotlin.platform.type` attribute),
/// `jvmMain.kmp_variants` omits the library even though `jvmMain`'s
/// classpath includes it. `commonMain` still sees `commonMain` (not
/// `nonJvmMain`), while a platform that genuinely lacks the library still
/// hides it.
#[test]
fn a_platform_concrete_artifact_without_kmp_variant_keeps_common_visible() {
    let tmp = tempfile::TempDir::new().unwrap();
    let common_jar = tmp.path().join("annotations-26.1.0-common.jar");
    let jvm_jar = tmp.path().join("annotations-23.0.0.jar");
    {
        let file = std::fs::File::create(&common_jar).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file(vlie_binary_archives::PROJECT_STRUCTURE_ENTRY, opts)
            .unwrap();
        std::io::Write::write_all(
            &mut zip,
            br#"{"projectStructure":{"variants":[
              {"name":"jvmApiElements","sourceSet":["commonMain"]},
              {"name":"jsApiElements","sourceSet":["nonJvmMain","commonMain"]}],
              "sourceSets":[
                {"name":"commonMain","dependsOn":[]},
                {"name":"nonJvmMain","dependsOn":["commonMain"]}]}}"#,
        )
        .unwrap();
        zip.start_file("commonMain/default/manifest", opts).unwrap();
        std::io::Write::write_all(&mut zip, b"unique_name=annotations_commonMain\n").unwrap();
        zip.start_file("nonJvmMain/default/manifest", opts).unwrap();
        std::io::Write::write_all(&mut zip, b"unique_name=annotations_nonJvmMain\n").unwrap();
        zip.finish().unwrap();
    }
    std::fs::write(&jvm_jar, b"").unwrap();

    let make_config =
        |jvm_classpath: serde_json::Value, jvm_scopes: serde_json::Value| -> ProjectConfig {
            serde_json::from_value(serde_json::json!({
                "version": 2,
                "build_system": "gradle",
                "jar_pool": [
                    {
                        "id": "org.jetbrains:annotations:26.1.0",
                        "group": "org.jetbrains",
                        "artifact": "annotations",
                        "version": "26.1.0",
                        "classifier": "common",
                        "path": common_jar.to_string_lossy(),
                        "scope": "commonMain"
                    },
                    {
                        "id": "org.jetbrains:annotations:23.0.0",
                        "group": "org.jetbrains",
                        "artifact": "annotations",
                        "version": "23.0.0",
                        "path": jvm_jar.to_string_lossy(),
                        "scope": "jvmMain"
                    }
                ],
                "modules": [{
                    "id": ":test-utils",
                    "path": "test-utils",
                    "source_roots": [],
                    "dependency_refs": [
                        {"ref": 0, "scope": "commonMain"},
                        {"ref": 1, "scope": "jvmMain"}
                    ],
                    "compilations": [
                        {
                            "name": "commonMain",
                            "target_platform": "common",
                            "source_roots": [],
                            "scopes": ["commonMain"],
                            "classpath": [{"ref": 0}]
                        },
                        {
                            "name": "jvmMain",
                            "target_platform": "jvm",
                            "kmp_default_source_set": true,
                            "kmp_depends_on": ["commonMain"],
                            "source_roots": [],
                            "scopes": jvm_scopes,
                            "classpath": jvm_classpath,
                            "kmp_variants": {
                                "org.example:other": ["jvmApiElements"]
                            }
                        },
                        {
                            "name": "jsMain",
                            "target_platform": "js",
                            "kmp_default_source_set": true,
                            "kmp_depends_on": ["commonMain"],
                            "source_roots": [],
                            "scopes": ["jsMain"],
                            "kmp_variants": {
                                "org.jetbrains:annotations": ["jsApiElements"]
                            }
                        }
                    ]
                }]
            }))
            .unwrap()
        };

    let config = make_config(
        serde_json::json!([{"ref": 1}]),
        serde_json::json!(["jvmMain"]),
    );
    let module = &config.modules[0];
    let mut composites = CompositeArchives::default();
    let views = kmp_source_sets(
        &config,
        module,
        &module.compilations,
        &module.compilations[0],
        std::slice::from_ref(&common_jar),
        &mut composites,
    );
    assert_eq!(
        views.get(&common_jar).map(|s| s.as_ref()),
        Some(&[SmolStr::new("commonMain")][..]),
        "commonMain must see commonMain (and not nonJvmMain) when jvmMain resolves a concrete jar"
    );

    // When jvmMain truly lacks `org.jetbrains:annotations` on its classpath,
    // the library stays hidden from `commonMain`.
    let config_missing = make_config(serde_json::json!([]), serde_json::json!([]));
    let module_missing = &config_missing.modules[0];
    let views_missing = kmp_source_sets(
        &config_missing,
        module_missing,
        &module_missing.compilations,
        &module_missing.compilations[0],
        std::slice::from_ref(&common_jar),
        &mut composites,
    );
    assert_eq!(
        views_missing.get(&common_jar).map(|s| s.as_ref()),
        Some(&[][..]),
        "commonMain must still hide the library when a depending platform does not resolve it"
    );
}

/// Sibling case: when a model records scoped `dependency_refs` without an
/// explicit per-compilation `classpath` and includes an intermediate
/// `webMain` source set, `commonMain` sees `commonMain` via JVM's scoped
/// concrete artifact while `webMain` still sees `nonJvmMain` and
/// `commonMain`.
#[test]
fn scoped_concrete_jvm_artifact_and_intermediate_web_source_set() {
    let tmp = tempfile::TempDir::new().unwrap();
    let common_jar = tmp.path().join("lib-common.jar");
    let jvm_jar = tmp.path().join("lib-jvm.jar");
    {
        let file = std::fs::File::create(&common_jar).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file(vlie_binary_archives::PROJECT_STRUCTURE_ENTRY, opts)
            .unwrap();
        std::io::Write::write_all(
            &mut zip,
            br#"{"projectStructure":{"variants":[
              {"name":"jvmApiElements","sourceSet":["commonMain"]},
              {"name":"jsApiElements","sourceSet":["nonJvmMain","commonMain"]},
              {"name":"wasmJsApiElements","sourceSet":["nonJvmMain","commonMain"]}],
              "sourceSets":[
                {"name":"commonMain","dependsOn":[]},
                {"name":"nonJvmMain","dependsOn":["commonMain"]}]}}"#,
        )
        .unwrap();
        zip.start_file("commonMain/default/manifest", opts).unwrap();
        std::io::Write::write_all(&mut zip, b"unique_name=lib_commonMain\n").unwrap();
        zip.start_file("nonJvmMain/default/manifest", opts).unwrap();
        std::io::Write::write_all(&mut zip, b"unique_name=lib_nonJvmMain\n").unwrap();
        zip.finish().unwrap();
    }
    std::fs::write(&jvm_jar, b"").unwrap();

    let config: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": 2,
        "build_system": "gradle",
        "jar_pool": [
            {
                "id": "org.example:lib:2.0.0",
                "group": "org.example",
                "artifact": "lib",
                "version": "2.0.0",
                "classifier": "common",
                "path": common_jar.to_string_lossy(),
                "scope": "commonMain"
            },
            {
                "id": "org.example:lib:1.0.0",
                "group": "org.example",
                "artifact": "lib",
                "version": "1.0.0",
                "path": jvm_jar.to_string_lossy(),
                "scope": "jvmMain"
            }
        ],
        "modules": [{
            "id": ":app",
            "path": "app",
            "source_roots": [],
            "dependency_refs": [
                {"ref": 0, "scope": "commonMain"},
                {"ref": 1, "scope": "jvmMain"}
            ],
            "compilations": [
                {
                    "name": "commonMain",
                    "target_platform": "common",
                    "source_roots": [],
                    "scopes": ["commonMain"]
                },
                {
                    "name": "webMain",
                    "target_platform": "common",
                    "kmp_depends_on": ["commonMain"],
                    "source_roots": [],
                    "scopes": ["commonMain"]
                },
                {
                    "name": "jvmMain",
                    "target_platform": "jvm",
                    "kmp_default_source_set": true,
                    "kmp_depends_on": ["commonMain"],
                    "source_roots": [],
                    "scopes": ["jvmMain"],
                    "kmp_variants": {
                        "org.example:other": ["jvmApiElements"]
                    }
                },
                {
                    "name": "jsMain",
                    "target_platform": "js",
                    "kmp_default_source_set": true,
                    "kmp_depends_on": ["webMain"],
                    "source_roots": [],
                    "scopes": ["jsMain"],
                    "kmp_variants": {
                        "org.example:lib": ["jsApiElements"]
                    }
                },
                {
                    "name": "wasmJsMain",
                    "target_platform": "wasm",
                    "kmp_default_source_set": true,
                    "kmp_depends_on": ["webMain"],
                    "source_roots": [],
                    "scopes": ["wasmJsMain"],
                    "kmp_variants": {
                        "org.example:lib": ["wasmJsApiElements"]
                    }
                }
            ]
        }]
    }))
    .unwrap();

    let module = &config.modules[0];
    let mut composites = CompositeArchives::default();
    let common_views = kmp_source_sets(
        &config,
        module,
        &module.compilations,
        &module.compilations[0],
        std::slice::from_ref(&common_jar),
        &mut composites,
    );
    assert_eq!(
        common_views.get(&common_jar).map(|s| s.as_ref()),
        Some(&[SmolStr::new("commonMain")][..])
    );
    let web_views = kmp_source_sets(
        &config,
        module,
        &module.compilations,
        &module.compilations[1],
        std::slice::from_ref(&common_jar),
        &mut composites,
    );
    assert_eq!(
        web_views.get(&common_jar).map(|s| s.as_ref()),
        Some(&[SmolStr::new("nonJvmMain"), SmolStr::new("commonMain")][..])
    );
}

fn write_two_set_composite(path: &Path) {
    let file = std::fs::File::create(path).unwrap();
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file(vlie_binary_archives::PROJECT_STRUCTURE_ENTRY, opts)
        .unwrap();
    std::io::Write::write_all(
        &mut zip,
        br#"{"projectStructure":{"variants":[
          {"name":"jvmApiElements","sourceSet":["commonMain"]},
          {"name":"jsApiElements","sourceSet":["nonJvmMain","commonMain"]}],
          "sourceSets":[
            {"name":"commonMain","dependsOn":[]},
            {"name":"nonJvmMain","dependsOn":["commonMain"]}]}}"#,
    )
    .unwrap();
    zip.start_file("commonMain/default/manifest", opts).unwrap();
    std::io::Write::write_all(&mut zip, b"unique_name=lib_commonMain\n").unwrap();
    zip.start_file("nonJvmMain/default/manifest", opts).unwrap();
    std::io::Write::write_all(&mut zip, b"unique_name=lib_nonJvmMain\n").unwrap();
    zip.finish().unwrap();
}

/// A composite metadata JAR on a platform compilation's classpath is not a
/// concrete platform artifact, on either ordered or scoped classpaths.
#[test]
fn composite_only_platform_archive_does_not_count_as_concrete_artifact() {
    let tmp = tempfile::TempDir::new().unwrap();
    let common_jar = tmp.path().join("lib-common.jar");
    write_two_set_composite(&common_jar);

    for ordered in [true, false] {
        let jvm_classpath = if ordered {
            serde_json::json!([{"ref": 0}])
        } else {
            serde_json::json!([])
        };
        let config: ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": 2,
            "build_system": "gradle",
            "jar_pool": [{
                "id": "org.example:lib:2.0.0",
                "group": "org.example",
                "artifact": "lib",
                "version": "2.0.0",
                "classifier": "common",
                "path": common_jar.to_string_lossy(),
                "scope": "commonMain"
            }],
            "modules": [{
                "id": ":app",
                "path": "app",
                "source_roots": [],
                "dependency_refs": [
                    {"ref": 0, "scope": "commonMain"},
                    {"ref": 0, "scope": "jvmMain"}
                ],
                "compilations": [
                    {
                        "name": "commonMain",
                        "target_platform": "common",
                        "source_roots": [],
                        "scopes": ["commonMain"],
                        "classpath": [{"ref": 0}]
                    },
                    {
                        "name": "jvmMain",
                        "target_platform": "jvm",
                        "kmp_default_source_set": true,
                        "kmp_depends_on": ["commonMain"],
                        "source_roots": [],
                        "scopes": ["jvmMain"],
                        "classpath": jvm_classpath,
                        "kmp_variants": {}
                    },
                    {
                        "name": "jsMain",
                        "target_platform": "js",
                        "kmp_default_source_set": true,
                        "kmp_depends_on": ["commonMain"],
                        "source_roots": [],
                        "scopes": ["jsMain"],
                        "kmp_variants": {
                            "org.example:lib": ["jsApiElements"]
                        }
                    }
                ]
            }]
        }))
        .unwrap();
        let module = &config.modules[0];
        let mut composites = CompositeArchives::default();
        let views = kmp_source_sets(
            &config,
            module,
            &module.compilations,
            &module.compilations[0],
            std::slice::from_ref(&common_jar),
            &mut composites,
        );
        assert_eq!(
            views.get(&common_jar).map(|s| s.as_ref()),
            Some(&[][..]),
            "composite metadata JAR alone on jvmMain (ordered={ordered}) must not make commonMain visible"
        );
    }
}

/// Inline `module.dependencies` (without `dependency_refs` or explicit
/// `classpath`) support concrete-artifact detection and still reject a
/// composite-only or absent JVM dependency.
#[test]
fn inline_dependencies_concrete_fallback_and_negative_cases() {
    let tmp = tempfile::TempDir::new().unwrap();
    let common_jar = tmp.path().join("lib-common.jar");
    let jvm_jar = tmp.path().join("lib-jvm.jar");
    write_two_set_composite(&common_jar);
    std::fs::write(&jvm_jar, b"").unwrap();

    let run = |jvm_dep: Option<&Path>| {
        let mut deps = vec![serde_json::json!({
            "id": "org.example:lib:2.0.0",
            "group": "org.example",
            "artifact": "lib",
            "version": "2.0.0",
            "classifier": "common",
            "path": common_jar.to_string_lossy(),
            "scope": "commonMain"
        })];
        if let Some(path) = jvm_dep {
            deps.push(serde_json::json!({
                "id": "org.example:lib:1.0.0",
                "group": "org.example",
                "artifact": "lib",
                "version": "1.0.0",
                "path": path.to_string_lossy(),
                "scope": "jvmMain"
            }));
        }
        let config: ProjectConfig = serde_json::from_value(serde_json::json!({
            "version": 2,
            "build_system": "gradle",
            "modules": [{
                "id": ":app",
                "path": "app",
                "source_roots": [],
                "dependencies": deps,
                "compilations": [
                    {
                        "name": "commonMain",
                        "target_platform": "common",
                        "source_roots": [],
                        "scopes": ["commonMain"]
                    },
                    {
                        "name": "jvmMain",
                        "target_platform": "jvm",
                        "kmp_default_source_set": true,
                        "kmp_depends_on": ["commonMain"],
                        "source_roots": [],
                        "scopes": ["jvmMain"],
                        "kmp_variants": {}
                    },
                    {
                        "name": "jsMain",
                        "target_platform": "js",
                        "kmp_default_source_set": true,
                        "kmp_depends_on": ["commonMain"],
                        "source_roots": [],
                        "scopes": ["jsMain"],
                        "kmp_variants": {
                            "org.example:lib": ["jsApiElements"]
                        }
                    }
                ]
            }]
        }))
        .unwrap();
        let module = &config.modules[0];
        let mut composites = CompositeArchives::default();
        kmp_source_sets(
            &config,
            module,
            &module.compilations,
            &module.compilations[0],
            std::slice::from_ref(&common_jar),
            &mut composites,
        )
        .remove(&common_jar)
        .unwrap()
    };

    assert_eq!(run(Some(&jvm_jar)).as_ref(), &[SmolStr::new("commonMain")]);
    assert!(run(Some(&common_jar)).is_empty());
    assert!(run(None).is_empty());
}

/// An explicit `compilation.classpath` takes precedence over conflicting
/// scoped `dependency_refs`: if `jvmMain.classpath` omits the library,
/// a matching scoped `dependency_refs` entry must not make it visible.
#[test]
fn explicit_classpath_overrides_conflicting_scoped_dependencies() {
    let tmp = tempfile::TempDir::new().unwrap();
    let common_jar = tmp.path().join("lib-common.jar");
    let jvm_jar = tmp.path().join("lib-jvm.jar");
    let other_jar = tmp.path().join("other-jvm.jar");
    write_two_set_composite(&common_jar);
    std::fs::write(&jvm_jar, b"").unwrap();
    std::fs::write(&other_jar, b"").unwrap();

    let config: ProjectConfig = serde_json::from_value(serde_json::json!({
        "version": 2,
        "build_system": "gradle",
        "jar_pool": [
            {
                "id": "org.example:lib:2.0.0",
                "group": "org.example",
                "artifact": "lib",
                "version": "2.0.0",
                "classifier": "common",
                "path": common_jar.to_string_lossy(),
                "scope": "commonMain"
            },
            {
                "id": "org.example:lib:1.0.0",
                "group": "org.example",
                "artifact": "lib",
                "version": "1.0.0",
                "path": jvm_jar.to_string_lossy(),
                "scope": "jvmMain"
            },
            {
                "id": "org.example:other:1.0.0",
                "group": "org.example",
                "artifact": "other",
                "version": "1.0.0",
                "path": other_jar.to_string_lossy(),
                "scope": "jvmMain"
            }
        ],
        "modules": [{
            "id": ":app",
            "path": "app",
            "source_roots": [],
            "dependency_refs": [
                {"ref": 0, "scope": "commonMain"},
                {"ref": 1, "scope": "jvmMain"},
                {"ref": 2, "scope": "jvmMain"}
            ],
            "compilations": [
                {
                    "name": "commonMain",
                    "target_platform": "common",
                    "source_roots": [],
                    "scopes": ["commonMain"],
                    "classpath": [{"ref": 0}]
                },
                {
                    "name": "jvmMain",
                    "target_platform": "jvm",
                    "kmp_default_source_set": true,
                    "kmp_depends_on": ["commonMain"],
                    "source_roots": [],
                    "scopes": ["jvmMain"],
                    "classpath": [{"ref": 2}],
                    "kmp_variants": {}
                },
                {
                    "name": "jsMain",
                    "target_platform": "js",
                    "kmp_default_source_set": true,
                    "kmp_depends_on": ["commonMain"],
                    "source_roots": [],
                    "scopes": ["jsMain"],
                    "kmp_variants": {
                        "org.example:lib": ["jsApiElements"]
                    }
                }
            ]
        }]
    }))
    .unwrap();
    let module = &config.modules[0];
    let mut composites = CompositeArchives::default();
    let views = kmp_source_sets(
        &config,
        module,
        &module.compilations,
        &module.compilations[0],
        std::slice::from_ref(&common_jar),
        &mut composites,
    );
    assert_eq!(
        views.get(&common_jar).map(|s| s.as_ref()),
        Some(&[][..]),
        "explicit jvmMain.classpath without org.example:lib must override scoped dependency_refs"
    );
}
