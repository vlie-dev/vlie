// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;
use vlie_project_model::detector::{
    ConventionModule, DetectedBuildSystem, JavaVersion, KotlinVersion, detect_project,
    detect_project_from, enclosing_workspace, enclosing_workspace_from,
};
use vlie_test_mocks::MemoryWorkspaceSource;

fn workspace() -> (PathBuf, MemoryWorkspaceSource) {
    let root = std::path::absolute("virtual-detector").unwrap();
    let source = MemoryWorkspaceSource::new(root.clone());
    (root, source)
}

#[test]
fn detect_gradle_single_module() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle"), "");
    source.file(root.join("settings.gradle"), "");
    source.directory(root.join("src/main/java"));
    source.directory(root.join("src/main/kotlin"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
    assert_eq!(model.modules.len(), 1);
    assert_eq!(model.modules[0].source_roots.len(), 2);
}

#[test]
fn detect_gradle_multi_module() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle"), "");
    source.file(root.join("settings.gradle"), "");
    source.directory(root.join("src/main/java"));

    source.directory(root.join("submodule"));
    source.file(root.join("submodule").join("build.gradle"), "");
    source.directory(root.join("submodule/src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
    assert_eq!(model.modules.len(), 2);
}

#[test]
fn detect_maven_single_module() {
    let (root, mut source) = workspace();
    source.file(root.join("pom.xml"), "");
    source.directory(root.join("src/main/java"));
    source.directory(root.join("src/test/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Maven);
    assert_eq!(model.modules.len(), 1);
    assert_eq!(model.modules[0].source_roots.len(), 2);
}

#[test]
fn detect_maven_multi_module() {
    let (root, mut source) = workspace();
    source.file(root.join("pom.xml"), "");
    source.directory(root.join("src/main/java"));

    source.directory(root.join("module1"));
    source.file(root.join("module1").join("pom.xml"), "");
    source.directory(root.join("module1/src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Maven);
    assert_eq!(model.modules.len(), 2);
}

#[test]
fn detect_no_build_system() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root);
    assert!(model.is_none());
}

#[test]
fn convention_module_single() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/main/java"));
    source.directory(root.join("src/main/kotlin"));
    source.directory(root.join("src/test/java"));

    let module = ConventionModule::from_source(&source, &root);
    assert_eq!(module.source_roots.len(), 3);
}

#[test]
fn convention_module_from_conventions() {
    let (root, mut source) = workspace();
    source.directory(root.join("src/main/resources"));

    let module = ConventionModule::from_source(&source, &root);
    assert_eq!(module.source_roots.len(), 1);
    assert_eq!(
        module.source_roots[0].kind,
        vlie_project_model::convention::SourceRootKind::Resource
    );
}

#[test]
fn detect_gradle_java_version_source_compatibility() {
    let (root, mut source) = workspace();
    source.file(
        root.join("build.gradle.kts"),
        "sourceCompatibility = \"17\"\n",
    );
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(17)));
}

#[test]
fn detect_gradle_java_version_target_compatibility() {
    let (root, mut source) = workspace();
    source.file(
        root.join("build.gradle.kts"),
        "targetCompatibility = \"11\"\n",
    );
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(11)));
}

#[test]
fn detect_gradle_java_version_jvm_target() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle.kts"), "jvmTarget = \"21\"\n");
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(21)));
}

#[test]
fn detect_gradle_java_version_groovy_format() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle"), "sourceCompatibility = '1.8'\n");
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(8)));
}

#[test]
fn detect_gradle_no_java_version() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle.kts"), "plugins { id(\"java\") }\n");
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules[0].java_version, None);
}

#[test]
fn detect_gradle_multi_module_java_version_per_module() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle"), "");
    source.file(root.join("settings.gradle"), "");
    source.file(root.join("build.gradle"), "sourceCompatibility = \"17\"\n");
    source.directory(root.join("src/main/java"));

    source.directory(root.join("submodule"));
    source.file(root.join("submodule").join("build.gradle"), "");
    source.file(
        root.join("submodule/build.gradle"),
        "sourceCompatibility = \"11\"\n",
    );
    source.directory(root.join("submodule/src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules.len(), 2);
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(17)));
    assert_eq!(model.modules[1].java_version, Some(JavaVersion(11)));
}

#[test]
fn detect_gradle_settings_only() {
    let (root, mut source) = workspace();
    source.file(root.join("settings.gradle.kts"), "");
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
    assert_eq!(model.modules.len(), 1);
}

#[test]
fn detect_maven_by_pom_xml() {
    let (root, mut source) = workspace();
    source.file(root.join("pom.xml"), "");
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Maven);
}

#[test]
fn detect_gradle_kts() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle.kts"), "");
    source.directory(root.join("src/main/kotlin"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
}

#[test]
fn convention_model_root_is_absolute() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle"), "");
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert!(model.root.is_absolute());
}

#[test]
fn convention_module_path_is_absolute() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle"), "");
    source.directory(root.join("src/main/java"));

    let module = ConventionModule::from_source(&source, &root);
    assert!(module.path.is_absolute());
}

#[test]
fn detect_gradle_no_submodules() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle"), "");
    source.file(root.join("settings.gradle"), "");
    source.directory(root.join("src/main/java"));
    source.directory(root.join("subdir-no-build"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules.len(), 1);
}

#[test]
fn detect_maven_deeply_nested_only_top_level() {
    let (root, mut source) = workspace();
    source.file(root.join("pom.xml"), "");
    source.directory(root.join("src/main/java"));
    source.directory(root.join("submodule/src/main/java"));
    source.file(root.join("submodule/pom.xml"), "");
    source.directory(root.join("submodule/nested"));
    source.file(root.join("submodule/nested/pom.xml"), "");

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules.len(), 2);
}

#[test]
fn detect_gradle_groovy_file() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle"), "");
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
}

#[test]
fn detect_maven_multi_module_with_java_version() {
    let (root, mut source) = workspace();
    source.file(root.join("pom.xml"), "");
    source.directory(root.join("src/main/java"));

    source.directory(root.join("module1"));
    source.file(root.join("module1").join("pom.xml"), "");
    source.directory(root.join("module1/src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules.len(), 2);
    assert_eq!(model.build_system, DetectedBuildSystem::Maven);
}

#[test]
fn detect_project_returns_none_for_empty_dir() {
    let (root, source) = workspace();

    let model = detect_project_from(&source, &root);
    assert!(model.is_none());
}

#[test]
fn convention_module_from_conventions_detects_java_version() {
    let (root, mut source) = workspace();
    source.file(
        root.join("build.gradle.kts"),
        "sourceCompatibility = \"17\"\n",
    );
    source.directory(root.join("src/main/java"));

    let module = ConventionModule::from_source(&source, &root);
    assert_eq!(module.java_version, Some(JavaVersion(17)));
}

#[test]
fn convention_module_single_detects_java_version() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle.kts"), "jvmTarget = \"21\"\n");
    source.directory(root.join("src/main/kotlin"));

    let module = ConventionModule::from_source(&source, &root);
    assert_eq!(module.java_version, Some(JavaVersion(21)));
}

#[test]
fn detect_gradle_kotlin_version_kotlin_dsl_quotes() {
    let (root, mut source) = workspace();
    source.file(
        root.join("build.gradle.kts"),
        "kotlinOptions {\n    languageVersion = \"2.1\"\n}\n",
    );
    source.directory(root.join("src/main/kotlin"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(
        model.modules[0].kotlin_version,
        Some(KotlinVersion::new(2, 1))
    );
}

#[test]
fn detect_gradle_kotlin_version_groovy_dsl_quotes() {
    let (root, mut source) = workspace();
    source.file(
        root.join("build.gradle"),
        "kotlinOptions {\n    languageVersion = '2.0'\n}\n",
    );
    source.directory(root.join("src/main/kotlin"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(
        model.modules[0].kotlin_version,
        Some(KotlinVersion::new(2, 0))
    );
}

#[test]
fn detect_gradle_no_kotlin_version() {
    let (root, mut source) = workspace();
    source.file(
        root.join("build.gradle.kts"),
        "plugins { kotlin(\"jvm\") }\n",
    );
    source.directory(root.join("src/main/kotlin"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules[0].kotlin_version, None);
}

#[test]
fn detect_gradle_java_and_kotlin_version_from_same_file() {
    let (root, mut source) = workspace();
    source.file(
        root.join("build.gradle.kts"),
        "sourceCompatibility = \"17\"\nkotlinOptions {\n    languageVersion = \"2.1\"\n}\n",
    );
    source.directory(root.join("src/main/kotlin"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(17)));
    assert_eq!(
        model.modules[0].kotlin_version,
        Some(KotlinVersion::new(2, 1))
    );
}

#[test]
fn detect_gradle_multi_module_kotlin_version_per_module() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle"), "");
    source.file(root.join("settings.gradle"), "");
    source.file(
        root.join("build.gradle"),
        "kotlinOptions {\n    languageVersion = \"2.0\"\n}\n",
    );
    source.directory(root.join("src/main/kotlin"));

    source.directory(root.join("submodule"));
    source.file(root.join("submodule").join("build.gradle"), "");
    source.file(
        root.join("submodule/build.gradle"),
        "kotlinOptions {\n    languageVersion = \"2.1\"\n}\n",
    );
    source.directory(root.join("submodule/src/main/kotlin"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules.len(), 2);
    assert_eq!(
        model.modules[0].kotlin_version,
        Some(KotlinVersion::new(2, 0))
    );
    assert_eq!(
        model.modules[1].kotlin_version,
        Some(KotlinVersion::new(2, 1))
    );
}

#[test]
fn convention_module_from_conventions_detects_kotlin_version() {
    let (root, mut source) = workspace();
    source.file(root.join("build.gradle.kts"), "languageVersion = \"2.1\"\n");
    source.directory(root.join("src/main/kotlin"));

    let module = ConventionModule::from_source(&source, &root);
    assert_eq!(module.kotlin_version, Some(KotlinVersion::new(2, 1)));
}

#[test]
fn detect_maven_java_version_release() {
    let (root, mut source) = workspace();
    source.file(
        root.join("pom.xml"),
        "<project><properties><maven.compiler.release>17</maven.compiler.release></properties></project>",
    );
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(17)));
}

#[test]
fn detect_maven_java_version_source_target_old_style() {
    let (root, mut source) = workspace();
    source.file(
        root.join("pom.xml"),
        "<project><properties><maven.compiler.source>1.8</maven.compiler.source><maven.compiler.target>1.8</maven.compiler.target></properties></project>",
    );
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(8)));
}

#[test]
fn detect_maven_kotlin_version() {
    let (root, mut source) = workspace();
    source.file(
        root.join("pom.xml"),
        "<project><properties><kotlin.compiler.languageVersion>2.1</kotlin.compiler.languageVersion></properties></project>",
    );
    source.directory(root.join("src/main/kotlin"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(
        model.modules[0].kotlin_version,
        Some(KotlinVersion::new(2, 1))
    );
}

#[test]
fn detect_maven_java_and_kotlin_version_from_same_file() {
    let (root, mut source) = workspace();
    source.file(
        root.join("pom.xml"),
        "<project><properties><maven.compiler.release>21</maven.compiler.release><kotlin.compiler.languageVersion>2.0</kotlin.compiler.languageVersion></properties></project>",
    );
    source.directory(root.join("src/main/kotlin"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(21)));
    assert_eq!(
        model.modules[0].kotlin_version,
        Some(KotlinVersion::new(2, 0))
    );
}

#[test]
fn detect_maven_no_version_declared() {
    let (root, mut source) = workspace();
    source.file(root.join("pom.xml"), "<project></project>");
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules[0].java_version, None);
    assert_eq!(model.modules[0].kotlin_version, None);
}

/// The Maven property tag names contain literal `.` characters
/// (`maven.compiler.release`); the pattern built from them must escape
/// those dots, not treat them as the regex any-character wildcard.
#[test]
fn detect_maven_java_version_does_not_treat_dots_in_tag_name_as_wildcards() {
    let (root, mut source) = workspace();
    source.file(
        root.join("pom.xml"),
        "<project><properties><mavenXcompilerXrelease>17</mavenXcompilerXrelease></properties></project>",
    );
    source.directory(root.join("src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules[0].java_version, None);
}

#[test]
fn detect_maven_multi_module_version_per_module() {
    let (root, mut source) = workspace();
    source.file(root.join("pom.xml"), "<project></project>");
    source.directory(root.join("src/main/java"));

    source.directory(root.join("module1"));
    source.file(
        root.join("module1/pom.xml"),
        "<project><properties><maven.compiler.release>11</maven.compiler.release></properties></project>",
    );
    source.directory(root.join("module1/src/main/java"));

    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.modules.len(), 2);
    assert_eq!(model.modules[0].java_version, None);
    assert_eq!(model.modules[1].java_version, Some(JavaVersion(11)));
}

#[test]
fn a_directory_lies_in_the_workspace_its_markers_name() {
    for (markers, from, root) in [
        (&["pom.xml", "core/pom.xml"][..], "core/src", Some("")),
        (&["settings.gradle", "a/b/build.gradle"], "a/b", Some("")),
        (&["tools/pom.xml"], "tools", Some("tools")),
        (&[".vlie/project.json", "app/build.gradle"], "app", Some("")),
        (&[".vlie.toml"], "src", Some("")),
        (&[".vlie.toml", "app/pom.xml"], "app", Some("app")),
        (&["notes.txt"], "src", None),
    ] {
        let (workspace, mut source) = workspace();
        for marker in markers {
            source.file(workspace.join(marker), "");
        }
        let from = workspace.join(from);
        source.directory(&from);
        assert_eq!(
            enclosing_workspace_from(&source, &from),
            root.map(|root| workspace.join(root)),
            "{markers:?}"
        );
    }
}

#[test]
fn directory_named_like_descriptor_is_ignored_and_dotted_java_versions_parse_major() {
    let dir = TempDir::new().unwrap();
    // A directory named `pom.xml` must not trigger Maven detection.
    fs::create_dir_all(dir.path().join("pom.xml")).unwrap();
    assert!(detect_project(dir.path()).is_none());
    assert!(enclosing_workspace(dir.path()).is_none());

    // Dotted non-1.x versions like "17.0" and "21.0" must parse as 17 and 21,
    // while "1.8" still parses as 8.
    let g = TempDir::new().unwrap();
    fs::write(
        g.path().join("build.gradle"),
        "sourceCompatibility = \"21.0\"\n",
    )
    .unwrap();
    let gm = detect_project(g.path()).unwrap();
    assert_eq!(gm.modules[0].java_version, Some(JavaVersion(21)));

    let m = TempDir::new().unwrap();
    // Non-UTF-8 byte in comment + dotted "17.0" release.
    let mut pom_bytes = b"<project><!-- \xff --><properties><maven.compiler.release>17.0</maven.compiler.release></properties></project>".to_vec();
    pom_bytes.push(b'\n');
    fs::write(m.path().join("pom.xml"), pom_bytes).unwrap();
    let mm = detect_project(m.path()).unwrap();
    assert_eq!(mm.modules[0].java_version, Some(JavaVersion(17)));
    let mut memory = MemoryWorkspaceSource::new(m.path());
    memory.file(
        m.path().join("pom.xml"),
        fs::read(m.path().join("pom.xml")).unwrap(),
    );
    assert_eq!(detect_project_from(&memory, m.path()), Some(mm));
}

#[test]
fn discovery_requires_authorized_regular_descriptors_and_exact_bazel_names() {
    use vlie_project_model::detector::bazel_workspace_marker_from;
    use vlie_project_model::discovery::WorkspaceSource;

    let (root, mut source) = workspace();
    let external = root.with_extension("outside");
    source.file(external.join("pom.xml"), "<project/>");
    source.link(root.join("pom.xml"), external.join("pom.xml"));
    source.directory(root.join("build.gradle"));
    source.file(root.join("workspace"), "");
    source.case_alias(root.join("WORKSPACE"), root.join("workspace"));

    assert!(source.is_file(&root.join("WORKSPACE")));
    assert!(bazel_workspace_marker_from(&source, &root).is_none());
    assert!(detect_project_from(&source, &root).is_none());
    assert!(detect_project_from(&source, &external).is_none());
    assert!(detect_project_from(&source, &root.join("missing")).is_none());

    source.file(root.join("WORKSPACE.bazel"), "");
    assert_eq!(
        bazel_workspace_marker_from(&source, &root),
        Some(root.join("WORKSPACE.bazel"))
    );
    source.file(root.join("MODULE.bazel"), "");
    assert_eq!(
        bazel_workspace_marker_from(&source, &root),
        Some(root.join("MODULE.bazel"))
    );
    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Bazel);
    assert_eq!(model.modules.len(), 1);
}

#[test]
fn discovery_prefers_gradle_then_maven_and_sorts_only_immediate_modules() {
    let (root, mut source) = workspace();
    source.file(root.join("MODULE.bazel"), "");
    source.file(root.join("pom.xml"), "<project/>");
    source.file(root.join("z/pom.xml"), "<project/>");
    source.file(root.join("a/build.gradle"), "");
    source.file(root.join("other/deep/pom.xml"), "<project/>");
    let maven = detect_project_from(&source, &root).unwrap();
    assert_eq!(maven.build_system, DetectedBuildSystem::Maven);
    assert_eq!(
        maven
            .modules
            .iter()
            .map(|m| m.path.clone())
            .collect::<Vec<_>>(),
        vec![root.clone(), root.join("z")]
    );

    source.file(root.join("settings.gradle"), "");
    let gradle = detect_project_from(&source, &root).unwrap();
    assert_eq!(gradle.build_system, DetectedBuildSystem::Gradle);
    assert_eq!(
        gradle
            .modules
            .iter()
            .map(|m| m.path.clone())
            .collect::<Vec<_>>(),
        vec![root.clone(), root.join("a"), root.join("z")]
    );
}

#[test]
fn discovery_version_fallback_skips_unreadable_and_oversized_build_files() {
    let (root, mut source) = workspace();
    source.unreadable(root.join("build.gradle.kts"));
    source.file(root.join("build.gradle"), vec![b'x'; 4 * 1024 * 1024 + 1]);
    source.file(root.join("pom.xml"), "<maven.compiler.release>21</maven.compiler.release><kotlin.compiler.languageVersion>2.1</kotlin.compiler.languageVersion>");
    let model = detect_project_from(&source, &root).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(21)));
    assert_eq!(
        model.modules[0].kotlin_version,
        Some("2.1".parse().unwrap())
    );

    source.file(root.join("build.gradle.kts"), "jvmTarget = '17'");
    let module = ConventionModule::from_source(&source, &root);
    assert_eq!(module.java_version, Some(JavaVersion(17)));
    assert_eq!(module.kotlin_version, None);
}
