// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for exporting consumer-visible JVM API classpaths from
//! Kotlin Multiplatform Gradle producers (`jvmMain` / `jvmApiElements`).

use super::super::config::ClasspathItem;
use super::*;

fn lacks(requirement: &str, available: bool) -> bool {
    if !available {
        eprintln!("skipping: {requirement} is not available");
    }
    !available
}

/// A Kotlin Multiplatform producer with a JVM target exports its `jvmMain`
/// compilation and consumer-visible `jvmApiElements` archives into
/// `exported_classpath`, excluding private implementation archives.
///
/// Runs the real init script, so it needs `gradle` on `PATH`.
#[test]
fn kmp_producer_exports_jvm_api_classpath() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("producer/src/commonMain/kotlin")).unwrap();
    std::fs::create_dir_all(root.join("producer/src/jvmMain/kotlin")).unwrap();
    let api_jar = root.join("libs/api-lib.jar");
    let impl_jar = root.join("libs/private-impl.jar");
    std::fs::create_dir_all(root.join("libs")).unwrap();
    std::fs::write(&api_jar, b"jar").unwrap();
    std::fs::write(&impl_jar, b"jar").unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'kmp-export'\ninclude ':producer'",
    )
    .unwrap();
    std::fs::write(
        root.join("producer/build.gradle"),
        format!(
            r#"
            def source = {{ n, parents ->
                new Expando(name:n, dependsOn:parents,
                    kotlin:new Expando(srcDirs:[file("src/$n/kotlin")]))
            }}
            def jvmJar = tasks.register('jvmJar', Jar) {{
                archiveFileName = 'producer-jvm.jar'
                destinationDirectory = layout.buildDirectory.dir('libs')
            }}
            configurations.create('jvmApiElements') {{
                canBeConsumed = true
                canBeResolved = false
                attributes.attribute(
                    org.gradle.api.attributes.Usage.USAGE_ATTRIBUTE,
                    objects.named(org.gradle.api.attributes.Usage,
                        org.gradle.api.attributes.Usage.JAVA_API)
                )
                attributes.attribute(
                    org.gradle.api.attributes.java.TargetJvmEnvironment.TARGET_JVM_ENVIRONMENT_ATTRIBUTE,
                    objects.named(org.gradle.api.attributes.java.TargetJvmEnvironment,
                        org.gradle.api.attributes.java.TargetJvmEnvironment.STANDARD_JVM)
                )
                outgoing.artifact(jvmJar)
            }}
            configurations.create('jvmCompileClasspath') {{
                canBeResolved = true
                canBeConsumed = false
            }}
            dependencies {{
                jvmApiElements files('{}')
                jvmCompileClasspath files('{}', '{}')
            }}
            def common = source('commonMain', [])
            def jvm = source('jvmMain', [common])
            def comp = {{ set, name, classpath ->
                new Expando(name:name, defaultSourceSet:set,
                    compileDependencyConfigurationName:classpath,
                    output:new Expando(classesDirs:files()))
            }}
            extensions.add('kotlin', new Expando(
                targets:[
                    new Expando(platformType:'common', compilations:[comp(common, 'main', 'metadata')]),
                    new Expando(platformType:'jvm', artifactsTaskName:'jvmJar',
                        apiElementsConfigurationName:'jvmApiElements',
                        compilations:[comp(jvm, 'main', 'jvmCompileClasspath')])
                ],
                sourceSets:[common, jvm]))
            "#,
            api_jar.display(),
            api_jar.display(),
            impl_jar.display(),
        ),
    )
    .unwrap();

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let producer = model.modules.iter().find(|m| m.id == ":producer").unwrap();
    assert!(!producer.exported_classpath_incomplete);
    assert_eq!(
        producer.exported_classpath.first(),
        Some(&ClasspathItem::Compilation {
            module: ":producer".into(),
            compilation: "jvmMain".into(),
        })
    );
    let exported_paths: Vec<&str> = producer
        .exported_classpath
        .iter()
        .filter_map(|item| match item {
            ClasspathItem::Archive { index } => model.jar_pool.get(*index).map(|d| d.path.as_str()),
            ClasspathItem::Compilation { .. } => None,
        })
        .collect();
    assert!(
        exported_paths.iter().any(|p| p.ends_with("api-lib.jar")),
        "exported_classpath must include jvmApiElements archive: {exported_paths:?}"
    );
    assert!(
        !exported_paths
            .iter()
            .any(|p| p.ends_with("private-impl.jar")),
        "exported_classpath must exclude private implementation archive: {exported_paths:?}"
    );
}

/// When a KMP producer's `jvmApiElements` configuration has an unresolvable
/// API dependency, Gradle sync still exports the resolved portion, marks
/// `exported_classpath_incomplete: true`, marks `jvmMain` incomplete, and
/// reports the failing coordinate in `failed_builds` (`REQ-8661`).
///
/// Runs the real init script, so it needs `gradle` on `PATH`.
#[test]
fn kmp_producer_with_failing_api_dependency_marks_exported_classpath_incomplete() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("producer/src/commonMain/kotlin")).unwrap();
    std::fs::create_dir_all(root.join("producer/src/jvmMain/kotlin")).unwrap();
    let api_jar = root.join("libs/api-lib.jar");
    std::fs::create_dir_all(root.join("libs")).unwrap();
    std::fs::write(&api_jar, b"jar").unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'kmp-export-broken'\ninclude ':producer'",
    )
    .unwrap();
    std::fs::write(
        root.join("producer/build.gradle"),
        format!(
            r#"
            def source = {{ n, parents ->
                new Expando(name:n, dependsOn:parents,
                    kotlin:new Expando(srcDirs:[file("src/$n/kotlin")]))
            }}
            def jvmJar = tasks.register('jvmJar', Jar) {{
                archiveFileName = 'producer-jvm.jar'
                destinationDirectory = layout.buildDirectory.dir('libs')
            }}
            configurations.create('jvmApiElements') {{
                canBeConsumed = true
                canBeResolved = false
                attributes.attribute(
                    org.gradle.api.attributes.Usage.USAGE_ATTRIBUTE,
                    objects.named(org.gradle.api.attributes.Usage,
                        org.gradle.api.attributes.Usage.JAVA_API)
                )
                attributes.attribute(
                    org.gradle.api.attributes.java.TargetJvmEnvironment.TARGET_JVM_ENVIRONMENT_ATTRIBUTE,
                    objects.named(org.gradle.api.attributes.java.TargetJvmEnvironment,
                        org.gradle.api.attributes.java.TargetJvmEnvironment.STANDARD_JVM)
                )
                outgoing.artifact(jvmJar)
            }}
            configurations.create('jvmCompileClasspath') {{
                canBeResolved = true
                canBeConsumed = false
            }}
            dependencies {{
                jvmApiElements files('{}')
                jvmApiElements 'org.missing:broken-api:9.9.9'
                jvmCompileClasspath files('{}')
            }}
            def common = source('commonMain', [])
            def jvm = source('jvmMain', [common])
            def comp = {{ set, name, classpath ->
                new Expando(name:name, defaultSourceSet:set,
                    compileDependencyConfigurationName:classpath,
                    output:new Expando(classesDirs:files()))
            }}
            extensions.add('kotlin', new Expando(
                targets:[
                    new Expando(platformType:'common', compilations:[comp(common, 'main', 'metadata')]),
                    new Expando(platformType:'jvm', artifactsTaskName:'jvmJar',
                        apiElementsConfigurationName:'jvmApiElements',
                        compilations:[comp(jvm, 'main', 'jvmCompileClasspath')])
                ],
                sourceSets:[common, jvm]))
            "#,
            api_jar.display(),
            api_jar.display(),
        ),
    )
    .unwrap();

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let producer = model.modules.iter().find(|m| m.id == ":producer").unwrap();
    assert!(
        producer.exported_classpath_incomplete,
        "failed API dependency must mark exported_classpath_incomplete"
    );
    assert!(!model.is_complete());
    assert!(
        model.failed_builds.iter().any(|f| {
            f.error.contains("org.missing:broken-api:9.9.9") && f.error.contains("exportedApi")
        }),
        "failed API dependency must be reported under exportedApi in failed_builds: {:?}",
        model.failed_builds
    );
    let jvm_main = producer
        .compilations
        .iter()
        .find(|c| c.name == "jvmMain")
        .unwrap();
    assert!(
        !jvm_main.classpath_incomplete,
        "export resolution failure must not mark the producer's own jvmMain compilation incomplete"
    );
    let exported_paths: Vec<&str> = producer
        .exported_classpath
        .iter()
        .filter_map(|item| match item {
            ClasspathItem::Archive { index } => model.jar_pool.get(*index).map(|d| d.path.as_str()),
            ClasspathItem::Compilation { .. } => None,
        })
        .collect();
    assert!(
        exported_paths.iter().any(|p| p.ends_with("api-lib.jar")),
        "resolved portion of jvmApiElements must still be exported: {exported_paths:?}"
    );
}

/// When repositories are declared only in a subproject (not in the root
/// project), exported API resolution runs on the owning project so external
/// `api` dependencies resolve cleanly without marking the model incomplete.
///
/// Runs the real init script, so it needs `gradle` on `PATH`.
#[test]
fn subproject_only_repositories_resolve_exported_api_classpath() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let repo_dir = root.join("local-repo/org/example/ext-api/1.0");
    std::fs::create_dir_all(&repo_dir).unwrap();
    std::fs::write(repo_dir.join("ext-api-1.0.jar"), b"jar").unwrap();
    std::fs::write(
        repo_dir.join("ext-api-1.0.pom"),
        r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
          <modelVersion>4.0.0</modelVersion>
          <groupId>org.example</groupId>
          <artifactId>ext-api</artifactId>
          <version>1.0</version>
        </project>"#,
    )
    .unwrap();

    std::fs::create_dir_all(root.join("producer/src/main/java/example")).unwrap();
    std::fs::write(
        root.join("producer/src/main/java/example/Api.java"),
        "package example; public class Api {}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'subproject-repos'\ninclude ':producer'",
    )
    .unwrap();
    // Root build declares NO repositories; only `:producer` declares them.
    std::fs::write(
        root.join("producer/build.gradle"),
        format!(
            r#"
            plugins {{ id 'java-library' }}
            repositories {{
                maven {{ url = uri('{}') }}
            }}
            dependencies {{
                api 'org.example:ext-api:1.0'
            }}
            "#,
            root.join("local-repo").display(),
        ),
    )
    .unwrap();

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let producer = model.modules.iter().find(|m| m.id == ":producer").unwrap();
    assert!(
        !producer.exported_classpath_incomplete,
        "subproject-only repository must resolve exported API cleanly: {:?}",
        model.failed_builds
    );
    assert!(
        model.is_complete(),
        "failed_builds: {:?}",
        model.failed_builds
    );
    let exported_paths: Vec<&str> = producer
        .exported_classpath
        .iter()
        .filter_map(|item| match item {
            ClasspathItem::Archive { index } => model.jar_pool.get(*index).map(|d| d.path.as_str()),
            ClasspathItem::Compilation { .. } => None,
        })
        .collect();
    assert!(
        exported_paths
            .iter()
            .any(|p| p.ends_with("ext-api-1.0.jar")),
        "exported_classpath must include external api jar: {exported_paths:?}"
    );
}
