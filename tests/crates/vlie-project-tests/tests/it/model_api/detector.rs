// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;
use tempfile::TempDir;
use vlie_project_model::detector::{
    ConventionModule, DetectedBuildSystem, JavaVersion, KotlinVersion, detect_project,
    enclosing_workspace,
};

fn create_file(dir: &Path, name: &str) {
    fs::write(dir.join(name), "").unwrap();
}

#[test]
fn detect_gradle_single_module() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "build.gradle");
    create_file(dir.path(), "settings.gradle");
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();
    fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
    assert_eq!(model.modules.len(), 1);
    assert_eq!(model.modules[0].source_roots.len(), 2);
}

#[test]
fn detect_gradle_multi_module() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "build.gradle");
    create_file(dir.path(), "settings.gradle");
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    fs::create_dir_all(dir.path().join("submodule")).unwrap();
    create_file(dir.path().join("submodule").as_path(), "build.gradle");
    fs::create_dir_all(dir.path().join("submodule/src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
    assert_eq!(model.modules.len(), 2);
}

#[test]
fn detect_maven_single_module() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "pom.xml");
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();
    fs::create_dir_all(dir.path().join("src/test/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Maven);
    assert_eq!(model.modules.len(), 1);
    assert_eq!(model.modules[0].source_roots.len(), 2);
}

#[test]
fn detect_maven_multi_module() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "pom.xml");
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    fs::create_dir_all(dir.path().join("module1")).unwrap();
    create_file(dir.path().join("module1").as_path(), "pom.xml");
    fs::create_dir_all(dir.path().join("module1/src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Maven);
    assert_eq!(model.modules.len(), 2);
}

#[test]
fn detect_no_build_system() {
    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path());
    assert!(model.is_none());
}

#[test]
fn convention_module_single() {
    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();
    fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();
    fs::create_dir_all(dir.path().join("src/test/java")).unwrap();

    let module = ConventionModule::single(dir.path());
    assert_eq!(module.source_roots.len(), 3);
}

#[test]
fn convention_module_from_conventions() {
    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join("src/main/resources")).unwrap();

    let module = ConventionModule::from_conventions(dir.path());
    assert_eq!(module.source_roots.len(), 1);
    assert_eq!(
        module.source_roots[0].kind,
        vlie_project_model::convention::SourceRootKind::Resource
    );
}

#[test]
fn detect_gradle_java_version_source_compatibility() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("build.gradle.kts"),
        "sourceCompatibility = \"17\"\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(17)));
}

#[test]
fn detect_gradle_java_version_target_compatibility() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("build.gradle.kts"),
        "targetCompatibility = \"11\"\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(11)));
}

#[test]
fn detect_gradle_java_version_jvm_target() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("build.gradle.kts"), "jvmTarget = \"21\"\n").unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(21)));
}

#[test]
fn detect_gradle_java_version_groovy_format() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("build.gradle"),
        "sourceCompatibility = '1.8'\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(8)));
}

#[test]
fn detect_gradle_no_java_version() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("build.gradle.kts"),
        "plugins { id(\"java\") }\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules[0].java_version, None);
}

#[test]
fn detect_gradle_multi_module_java_version_per_module() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "build.gradle");
    create_file(dir.path(), "settings.gradle");
    fs::write(
        dir.path().join("build.gradle"),
        "sourceCompatibility = \"17\"\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    fs::create_dir_all(dir.path().join("submodule")).unwrap();
    create_file(dir.path().join("submodule").as_path(), "build.gradle");
    fs::write(
        dir.path().join("submodule/build.gradle"),
        "sourceCompatibility = \"11\"\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("submodule/src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules.len(), 2);
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(17)));
    assert_eq!(model.modules[1].java_version, Some(JavaVersion(11)));
}

#[test]
fn detect_gradle_settings_only() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "settings.gradle.kts");
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
    assert_eq!(model.modules.len(), 1);
}

#[test]
fn detect_maven_by_pom_xml() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "pom.xml");
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Maven);
}

#[test]
fn detect_gradle_kts() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "build.gradle.kts");
    fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
}

#[test]
fn convention_model_root_is_absolute() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "build.gradle");
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert!(model.root.is_absolute());
}

#[test]
fn convention_module_path_is_absolute() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "build.gradle");
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let module = ConventionModule::single(dir.path());
    assert!(module.path.is_absolute());
}

#[test]
fn detect_gradle_no_submodules() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "build.gradle");
    create_file(dir.path(), "settings.gradle");
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();
    fs::create_dir_all(dir.path().join("subdir-no-build")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules.len(), 1);
}

#[test]
fn detect_maven_deeply_nested_only_top_level() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "pom.xml");
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();
    fs::create_dir_all(dir.path().join("submodule/src/main/java")).unwrap();
    create_file(&dir.path().join("submodule"), "pom.xml");
    fs::create_dir_all(dir.path().join("submodule/nested")).unwrap();
    create_file(&dir.path().join("submodule/nested"), "pom.xml");

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules.len(), 2);
}

#[test]
fn detect_gradle_groovy_file() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "build.gradle");
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.build_system, DetectedBuildSystem::Gradle);
}

#[test]
fn detect_maven_multi_module_with_java_version() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "pom.xml");
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    fs::create_dir_all(dir.path().join("module1")).unwrap();
    create_file(dir.path().join("module1").as_path(), "pom.xml");
    fs::create_dir_all(dir.path().join("module1/src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules.len(), 2);
    assert_eq!(model.build_system, DetectedBuildSystem::Maven);
}

#[test]
fn detect_project_returns_none_for_empty_dir() {
    let dir = TempDir::new().unwrap();

    let model = detect_project(dir.path());
    assert!(model.is_none());
}

#[test]
fn convention_module_from_conventions_detects_java_version() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("build.gradle.kts"),
        "sourceCompatibility = \"17\"\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let module = ConventionModule::from_conventions(dir.path());
    assert_eq!(module.java_version, Some(JavaVersion(17)));
}

#[test]
fn convention_module_single_detects_java_version() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("build.gradle.kts"), "jvmTarget = \"21\"\n").unwrap();
    fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

    let module = ConventionModule::single(dir.path());
    assert_eq!(module.java_version, Some(JavaVersion(21)));
}

#[test]
fn detect_gradle_kotlin_version_kotlin_dsl_quotes() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("build.gradle.kts"),
        "kotlinOptions {\n    languageVersion = \"2.1\"\n}\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(
        model.modules[0].kotlin_version,
        Some(KotlinVersion::new(2, 1))
    );
}

#[test]
fn detect_gradle_kotlin_version_groovy_dsl_quotes() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("build.gradle"),
        "kotlinOptions {\n    languageVersion = '2.0'\n}\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(
        model.modules[0].kotlin_version,
        Some(KotlinVersion::new(2, 0))
    );
}

#[test]
fn detect_gradle_no_kotlin_version() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("build.gradle.kts"),
        "plugins { kotlin(\"jvm\") }\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules[0].kotlin_version, None);
}

#[test]
fn detect_gradle_java_and_kotlin_version_from_same_file() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("build.gradle.kts"),
        "sourceCompatibility = \"17\"\nkotlinOptions {\n    languageVersion = \"2.1\"\n}\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(17)));
    assert_eq!(
        model.modules[0].kotlin_version,
        Some(KotlinVersion::new(2, 1))
    );
}

#[test]
fn detect_gradle_multi_module_kotlin_version_per_module() {
    let dir = TempDir::new().unwrap();
    create_file(dir.path(), "build.gradle");
    create_file(dir.path(), "settings.gradle");
    fs::write(
        dir.path().join("build.gradle"),
        "kotlinOptions {\n    languageVersion = \"2.0\"\n}\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

    fs::create_dir_all(dir.path().join("submodule")).unwrap();
    create_file(dir.path().join("submodule").as_path(), "build.gradle");
    fs::write(
        dir.path().join("submodule/build.gradle"),
        "kotlinOptions {\n    languageVersion = \"2.1\"\n}\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("submodule/src/main/kotlin")).unwrap();

    let model = detect_project(dir.path()).unwrap();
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
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("build.gradle.kts"),
        "languageVersion = \"2.1\"\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

    let module = ConventionModule::from_conventions(dir.path());
    assert_eq!(module.kotlin_version, Some(KotlinVersion::new(2, 1)));
}

#[test]
fn detect_maven_java_version_release() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("pom.xml"),
        "<project><properties><maven.compiler.release>17</maven.compiler.release></properties></project>",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(17)));
}

#[test]
fn detect_maven_java_version_source_target_old_style() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("pom.xml"),
        "<project><properties><maven.compiler.source>1.8</maven.compiler.source><maven.compiler.target>1.8</maven.compiler.target></properties></project>",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(8)));
}

#[test]
fn detect_maven_kotlin_version() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("pom.xml"),
        "<project><properties><kotlin.compiler.languageVersion>2.1</kotlin.compiler.languageVersion></properties></project>",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(
        model.modules[0].kotlin_version,
        Some(KotlinVersion::new(2, 1))
    );
}

#[test]
fn detect_maven_java_and_kotlin_version_from_same_file() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("pom.xml"),
        "<project><properties><maven.compiler.release>21</maven.compiler.release><kotlin.compiler.languageVersion>2.0</kotlin.compiler.languageVersion></properties></project>",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/kotlin")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules[0].java_version, Some(JavaVersion(21)));
    assert_eq!(
        model.modules[0].kotlin_version,
        Some(KotlinVersion::new(2, 0))
    );
}

#[test]
fn detect_maven_no_version_declared() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("pom.xml"), "<project></project>").unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules[0].java_version, None);
    assert_eq!(model.modules[0].kotlin_version, None);
}

/// The Maven property tag names contain literal `.` characters
/// (`maven.compiler.release`); the pattern built from them must escape
/// those dots, not treat them as the regex any-character wildcard.
#[test]
fn detect_maven_java_version_does_not_treat_dots_in_tag_name_as_wildcards() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("pom.xml"),
        "<project><properties><mavenXcompilerXrelease>17</mavenXcompilerXrelease></properties></project>",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
    assert_eq!(model.modules[0].java_version, None);
}

#[test]
fn detect_maven_multi_module_version_per_module() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("pom.xml"), "<project></project>").unwrap();
    fs::create_dir_all(dir.path().join("src/main/java")).unwrap();

    fs::create_dir_all(dir.path().join("module1")).unwrap();
    fs::write(
        dir.path().join("module1/pom.xml"),
        "<project><properties><maven.compiler.release>11</maven.compiler.release></properties></project>",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("module1/src/main/java")).unwrap();

    let model = detect_project(dir.path()).unwrap();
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
        let dir = tempfile::tempdir().expect("tempdir");
        for marker in markers {
            let path = dir.path().join(marker);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("directories");
            std::fs::write(path, "").expect("a marker");
        }
        let from = dir.path().join(from);
        std::fs::create_dir_all(&from).expect("the directory");
        // The temporary directory's own ancestors hold no marker.
        assert_eq!(
            enclosing_workspace(&from),
            root.map(|root| dir.path().join(root)),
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
}
