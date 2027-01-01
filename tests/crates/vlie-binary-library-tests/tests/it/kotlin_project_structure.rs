// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::collections::BTreeSet;
use vlie_binary_archives::{
    PROJECT_STRUCTURE_ENTRY, PlatformResolution, ProjectStructure, ProjectStructureError,
};
use vlie_core::KmpMetadataVisibility;

/// The structure metadata of `fixtures/kmplib-metadata-1.0.jar`, as the
/// Kotlin Gradle plugin 2.4.20 wrote it for a library whose `webMain`
/// (js, wasmJs) depends on `nonJvmMain`, which depends on `commonMain`.
const KMPLIB: &str = r#"{"projectStructure":{"formatVersion":"0.3.3","isPublishedAsRoot":"true",
    "variants":[
      {"name":"jsApiElements","sourceSet":["webMain","commonMain","nonJvmMain"]},
      {"name":"jsRuntimeElements","sourceSet":["webMain","commonMain","nonJvmMain"]},
      {"name":"jvmApiElements","sourceSet":["commonMain"]},
      {"name":"jvmRuntimeElements","sourceSet":["commonMain"]},
      {"name":"wasmJsApiElements","sourceSet":["webMain","commonMain","nonJvmMain"]},
      {"name":"wasmJsRuntimeElements","sourceSet":["webMain","commonMain","nonJvmMain"]}],
    "sourceSets":[
      {"name":"commonMain","dependsOn":[],"moduleDependency":["org.jetbrains.kotlin:kotlin-stdlib"],"binaryLayout":"klib"},
      {"name":"nonJvmMain","dependsOn":["commonMain"],"moduleDependency":[],"binaryLayout":"klib"},
      {"name":"webMain","dependsOn":["commonMain","nonJvmMain"],"moduleDependency":[],"binaryLayout":"klib"}]}}"#;

fn kmplib() -> ProjectStructure {
    ProjectStructure::parse(KMPLIB.as_bytes()).unwrap()
}

fn names(sets: &[SmolStr]) -> Vec<&str> {
    sets.iter().map(SmolStr::as_str).collect()
}

const JVM: &[&str] = &["jvmApiElements-published"];
const JS: &[&str] = &["jsApiElements-published"];
const WASM: &[&str] = &["wasmJsApiElements-published"];

/// The variants each platform compilation of a consumer resolved.
type Platforms<'a> = &'a [Option<&'a [&'a str]>];

/// Gradle 9.9.3 with the Kotlin Gradle plugin 2.4.20 gave a consumer
/// targeting jvm, js and wasmJs these transformed libraries of the
/// library: `compileCommonMainKotlinMetadata` and
/// `compileJvmAndJsMainKotlinMetadata` read `commonMain`, and
/// `compileWebMainKotlinMetadata` read `webMain`, `nonJvmMain` and
/// `commonMain`, in that order.
#[test]
fn a_consumer_sees_the_source_sets_gradle_transforms_for_it() {
    let structure = kmplib();
    let cases: [(&str, Platforms<'_>, &[&str]); 3] = [
        (
            "commonMain",
            &[Some(JVM), Some(JS), Some(WASM)],
            &["commonMain"],
        ),
        ("jvmAndJsMain", &[Some(JVM), Some(JS)], &["commonMain"]),
        (
            "webMain",
            &[Some(JS), Some(WASM)],
            &["webMain", "nonJvmMain", "commonMain"],
        ),
    ];
    for (consumer, platforms, expected) in cases {
        let resolved: Vec<PlatformResolution<'_, &str>> = platforms
            .iter()
            .map(|p| match p {
                Some(v) => PlatformResolution::Variants(v),
                None => PlatformResolution::Unrecorded,
            })
            .collect();
        assert_eq!(
            names(
                &structure.visible_source_sets_for(&resolved, KmpMetadataVisibility::AllPlatforms)
            ),
            expected,
            "consumer: {consumer}"
        );
    }
}

#[test]
fn a_platform_that_does_not_resolve_the_library_hides_all_of_it() {
    let none: &[&str] = &[];
    assert!(
        kmplib()
            .visible_source_sets_for(
                &[
                    PlatformResolution::Variants(JS),
                    PlatformResolution::Variants(none),
                ],
                KmpMetadataVisibility::AllPlatforms,
            )
            .is_empty()
    );
}

#[test]
fn pre_strict_visibility_uses_only_resolving_platforms() {
    let none: &[&str] = &[];
    let structure = kmplib();
    assert_eq!(
        names(&structure.visible_source_sets_for(
            &[
                PlatformResolution::Variants(JS),
                PlatformResolution::Variants(none),
                PlatformResolution::Unrecorded,
            ],
            KmpMetadataVisibility::ResolvedPlatforms,
        )),
        ["webMain", "nonJvmMain", "commonMain"]
    );
    assert!(
        structure
            .visible_source_sets_for(
                &[
                    PlatformResolution::Variants(none),
                    PlatformResolution::Unrecorded,
                ],
                KmpMetadataVisibility::ResolvedPlatforms,
            )
            .is_empty()
    );
}

/// A platform resolving the library to variants the structure metadata
/// doesn't list, such as a test-fixtures variant, is left out of the
/// intersection rather than emptying it.
#[test]
fn an_unlisted_variant_does_not_narrow_the_intersection() {
    let fixtures: &[&str] = &["jvmTestFixturesApiElements-published"];
    assert_eq!(
        names(&kmplib().visible_source_sets_for(
            &[
                PlatformResolution::Variants(JS),
                PlatformResolution::Variants(fixtures),
            ],
            KmpMetadataVisibility::AllPlatforms,
        )),
        ["webMain", "nonJvmMain", "commonMain"]
    );
}

#[test]
fn variants_of_one_platform_are_joined() {
    let both: &[&str] = &["jvmApiElements", "jsApiElements"];
    assert_eq!(
        names(&kmplib().visible_source_sets_for(
            &[PlatformResolution::Variants(both)],
            KmpMetadataVisibility::AllPlatforms,
        )),
        ["webMain", "nonJvmMain", "commonMain"]
    );
}

#[test]
fn without_recorded_variants_a_consumer_sees_what_every_variant_includes() {
    let structure = kmplib();
    let none: &[PlatformResolution<'_, &str>] = &[];
    assert_eq!(
        names(&structure.visible_source_sets_for(none, KmpMetadataVisibility::AllPlatforms)),
        ["commonMain"]
    );
    assert_eq!(
        names(&structure.visible_source_sets_for::<&str>(
            &[
                PlatformResolution::Unrecorded,
                PlatformResolution::Unrecorded,
            ],
            KmpMetadataVisibility::AllPlatforms,
        )),
        ["commonMain"]
    );
}

/// A platform compilation the project model records no variants for,
/// such as an Android compilation whose classpath the build couldn't
/// resolve, leaves the recorded ones to decide.
#[test]
fn an_unrecorded_platform_leaves_the_recorded_ones_to_decide() {
    assert_eq!(
        names(&kmplib().visible_source_sets_for(
            &[
                PlatformResolution::Variants(JS),
                PlatformResolution::Unrecorded,
            ],
            KmpMetadataVisibility::AllPlatforms,
        )),
        ["webMain", "nonJvmMain", "commonMain"]
    );
}

/// The structure metadata of kotlin-test 2.5.0's `-all.jar`, whose jvm
/// test-framework variants, published under capabilities of their own,
/// leave out `assertionsCommonMain`.
const KOTLIN_TEST: &str = r#"{"projectStructure":{"variants":[
      {"name":"jsApiElements","sourceSet":["assertionsCommonMain","commonMain","annotationsCommonMain"]},
      {"name":"jsRuntimeElements","sourceSet":["assertionsCommonMain","commonMain","annotationsCommonMain"]},
      {"name":"jvmApiElements","sourceSet":["assertionsCommonMain","commonMain","annotationsCommonMain"]},
      {"name":"jvmRuntimeElements","sourceSet":["assertionsCommonMain","commonMain","annotationsCommonMain"]},
      {"name":"jvmJUnitApiElements","sourceSet":["annotationsCommonMain","commonMain"]},
      {"name":"jvmJUnitRuntimeElements","sourceSet":["annotationsCommonMain","commonMain"]},
      {"name":"jvmJUnit5ApiElements","sourceSet":["annotationsCommonMain","commonMain"]},
      {"name":"jvmJUnit5RuntimeElements","sourceSet":["annotationsCommonMain","commonMain"]},
      {"name":"jvmTestNGApiElements","sourceSet":["annotationsCommonMain","commonMain"]},
      {"name":"jvmTestNGRuntimeElements","sourceSet":["annotationsCommonMain","commonMain"]},
      {"name":"nativeApiElements","sourceSet":["assertionsCommonMain","commonMain","annotationsCommonMain"]},
      {"name":"wasmJsApiElements","sourceSet":["assertionsCommonMain","commonMain","annotationsCommonMain"]},
      {"name":"wasmWasiApiElements","sourceSet":["assertionsCommonMain","commonMain","annotationsCommonMain"]}],
    "sourceSets":[
      {"name":"annotationsCommonMain","dependsOn":["commonMain"]},
      {"name":"assertionsCommonMain","dependsOn":["commonMain"]},
      {"name":"commonMain","dependsOn":[]}]}}"#;

/// A capability variant, resolved only beside its target's own
/// variant, doesn't narrow what a consumer with no recorded variants
/// sees, so kotlin-test's assertions stay visible.
#[test]
fn a_capability_variant_does_not_narrow_the_fallback() {
    let structure = ProjectStructure::parse(KOTLIN_TEST.as_bytes()).unwrap();
    let mut visible =
        structure.visible_source_sets_for::<&str>(&[], KmpMetadataVisibility::AllPlatforms);
    visible.sort();
    assert_eq!(
        names(&visible),
        [
            "annotationsCommonMain",
            "assertionsCommonMain",
            "commonMain"
        ]
    );
    // A jvm compilation that resolves kotlin-test-junit reads both.
    let junit: &[&str] = &["jvmApiElements", "jvmJUnitApiElements"];
    let mut visible = structure.visible_source_sets_for(
        &[PlatformResolution::Variants(junit)],
        KmpMetadataVisibility::AllPlatforms,
    );
    visible.sort();
    assert_eq!(
        names(&visible),
        [
            "annotationsCommonMain",
            "assertionsCommonMain",
            "commonMain"
        ]
    );
}

#[test]
fn metadata_feature_selection_compares_only_proper_target_prefixes() {
    let structure = ProjectStructure::parse(
        br#"{"projectStructure":{"variants":[
            {"name":"abcApiElements","sourceSet":["a","b","c"]},
            {"name":"abcFeatureApiElements","sourceSet":["a"]},
            {"name":"abcSourcesElements","sourceSet":["a","b"]},
            {"name":"abdApiElements","sourceSet":["a","b","c"]}
        ]}}"#,
    )
    .unwrap();
    assert_eq!(
        structure
            .visible_source_sets_for::<&str>(&[], KmpMetadataVisibility::AllPlatforms)
            .into_iter()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["a".into(), "b".into()])
    );
}

#[test]
fn a_variant_names_its_target() {
    for (variant, target) in [
        ("jvmApiElements-published", "jvm"),
        ("wasmJsRuntimeElements", "wasmJs"),
        ("metadataApiElements", "metadata"),
        ("custom", "custom"),
    ] {
        // A feature of the same target narrows nothing, while an unrelated
        // platform does narrow the fallback intersection.
        let document = format!(
            r#"{{"projectStructure":{{"variants":[{{"name":"{variant}","sourceSet":["a","b"]}},{{"name":"{target}FeatureApiElements","sourceSet":["a"]}}]}}}}"#
        );
        let structure = ProjectStructure::parse(document.as_bytes()).unwrap();
        let visible =
            structure.visible_source_sets_for::<&str>(&[], KmpMetadataVisibility::AllPlatforms);
        assert_eq!(
            visible.into_iter().collect::<BTreeSet<_>>(),
            BTreeSet::from(["a".into(), "b".into()]),
            "{variant}"
        );
    }
}

/// The order puts a source set before those it depends on, whatever
/// order the document lists them in.
#[test]
fn source_sets_are_ordered_most_specific_first() {
    let structure = ProjectStructure::parse(
        br#"{"projectStructure":{"variants":[{"name":"a","sourceSet":["commonMain","nativeMain","linuxMain","appleMain"]}],
            "sourceSets":[{"name":"commonMain","dependsOn":[]},{"name":"nativeMain","dependsOn":["commonMain"]},
            {"name":"linuxMain","dependsOn":["nativeMain"]},{"name":"appleMain","dependsOn":["nativeMain"]}]}}"#,
    )
    .unwrap();
    let order = structure.visible_source_sets_for(
        &[PlatformResolution::Variants(&["a"][..])],
        KmpMetadataVisibility::AllPlatforms,
    );
    let at = |name: &str| order.iter().position(|s| s == name).unwrap();
    assert!(at("linuxMain") < at("nativeMain"), "{order:?}");
    assert!(at("appleMain") < at("nativeMain"), "{order:?}");
    assert!(at("nativeMain") < at("commonMain"), "{order:?}");
}

/// A `dependsOn` cycle, which no Gradle build publishes, still yields
/// each visible source set once.
#[test]
fn a_depends_on_cycle_terminates() {
    let structure = ProjectStructure::parse(
        br#"{"projectStructure":{"variants":[{"name":"a","sourceSet":["x","y"]}],
            "sourceSets":[{"name":"x","dependsOn":["y"]},{"name":"y","dependsOn":["x"]}]}}"#,
    )
    .unwrap();
    let mut order = structure.visible_source_sets_for(
        &[PlatformResolution::Variants(&["a"][..])],
        KmpMetadataVisibility::AllPlatforms,
    );
    order.sort();
    assert_eq!(names(&order), ["x", "y"]);
}

#[test]
fn metadata_read_distinguishes_an_unreadable_structure_from_absence() {
    use std::io::Cursor;

    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .start_file(
            PROJECT_STRUCTURE_ENTRY,
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
    let mut bytes = writer.finish().unwrap().into_inner();
    bytes[0] = 0;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    assert!(ProjectStructure::read(&mut archive).is_err());
}

#[test]
fn a_malformed_document_is_rejected() {
    assert!(matches!(
        ProjectStructure::parse(br#"{"projectStructure":{"variants":7}}"#),
        Err(ProjectStructureError::Malformed(_))
    ));
}

/// A platform resolving a concrete non-KMP artifact contributes the
/// source sets every standalone variant includes, narrowing `nonJvmMain`
/// out of `commonMain` without hiding `commonMain`.
#[test]
fn a_concrete_artifact_platform_narrows_to_common_source_sets() {
    let structure = kmplib();
    assert_eq!(
        names(&structure.visible_source_sets_for(
            &[
                PlatformResolution::ConcreteArtifact,
                PlatformResolution::Variants(JS),
            ],
            KmpMetadataVisibility::AllPlatforms,
        )),
        ["commonMain"]
    );
    assert_eq!(
        names(&structure.visible_source_sets_for::<&str>(
            &[PlatformResolution::ConcreteArtifact],
            KmpMetadataVisibility::AllPlatforms,
        )),
        ["commonMain"]
    );
    let none: &[&str] = &[];
    assert!(
        structure
            .visible_source_sets_for(
                &[
                    PlatformResolution::ConcreteArtifact,
                    PlatformResolution::Variants(none),
                ],
                KmpMetadataVisibility::AllPlatforms,
            )
            .is_empty()
    );
    assert_eq!(
        names(&structure.visible_source_sets_for(
            &[
                PlatformResolution::ConcreteArtifact,
                PlatformResolution::Variants(none),
            ],
            KmpMetadataVisibility::ResolvedPlatforms,
        )),
        ["commonMain"]
    );
}
