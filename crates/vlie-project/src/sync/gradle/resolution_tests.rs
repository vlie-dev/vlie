// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the init script reports when resolution leaves something out
//! (REQ-8661, REQ-1129), run by a real Gradle: each test needs `gradle` on
//! `PATH`.

use std::path::{Path, PathBuf};

use vlie_common::testing::lacks;

use super::super::config::ProjectConfig;
use super::*;

/// Writes `files` into a new temporary build and syncs it, or `None` without
/// a `gradle` to run.
fn sync_build(files: &[(&str, &str)]) -> Option<(tempfile::TempDir, PathBuf, ProjectConfig)> {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return None;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    // A temporary build is trusted for this run, so buildSrc and included
    // builds sync too.
    options = options.with_trust_policy(crate::TrustPolicy::ClientTrusted);
    let config = sync_gradle(&root, &options).unwrap();
    Some((tmp, root, config))
}

/// The only report of an incomplete model, which is for unresolved
/// dependencies of the build at `path`.
fn report<'a>(config: &'a ProjectConfig, path: &str) -> &'a str {
    assert_eq!(config.failed_builds.len(), 1, "{:?}", config.failed_builds);
    let failed = &config.failed_builds[0];
    assert_eq!(failed.path, path);
    assert!(failed.unresolved_only, "{failed:?}");
    &failed.error
}

fn has_jar(config: &ProjectConfig, jar: &Path) -> bool {
    config.jar_pool.iter().any(|a| Path::new(&a.path) == jar)
}

const SOURCE: &str = "package p; class A {}\n";

/// A missing file dependency is reported, and an output this build has not
/// built yet is not.
#[test]
fn a_missing_file_dependency_is_reported_and_an_unbuilt_output_is_not() {
    let Some((_tmp, root, config)) = sync_build(&[
        ("settings.gradle", "rootProject.name = 'p'\n"),
        (
            "build.gradle",
            "plugins { id 'java' }\n\
             dependencies { implementation files('libs/a.jar', 'libs/gone.jar', \
             'build/libs/later.jar') }\n",
        ),
        ("libs/a.jar", ""),
        ("src/main/java/p/A.java", SOURCE),
    ]) else {
        return;
    };
    let report = report(&config, ".");
    let gone = root.join("libs/gone.jar");
    assert_eq!(report.lines().count(), 1, "{report}");
    assert!(
        report.starts_with("module :: 1 unresolved or skipped dependency: "),
        "{report}"
    );
    assert!(
        report.contains(&format!("missing file {}", gone.display())),
        "{report}"
    );
    assert!(!report.contains("later.jar"), "{report}");
    assert!(has_jar(&config, &root.join("libs/a.jar")));
}

/// A failed artifact transform is a failure of the lenient artifact view.
#[test]
fn a_failed_artifact_transform_is_reported() {
    let Some((_tmp, _root, config)) = sync_build(&[
        ("settings.gradle", "rootProject.name = 'p'\n"),
        (
            "build.gradle",
            "import org.gradle.api.artifacts.transform.*\n\
             plugins { id 'java' }\n\
             abstract class Boom implements TransformAction<TransformParameters.None> {\n\
               void transform(TransformOutputs outputs) { \
             throw new GradleException('boom') }\n\
             }\n\
             def type = Attribute.of('artifactType', String)\n\
             configurations.compileClasspath.attributes.attribute(type, 'boomed')\n\
             dependencies {\n\
               registerTransform(Boom) { from.attribute(type, 'jar'); \
             to.attribute(type, 'boomed') }\n\
               implementation files('libs/a.jar')\n\
             }\n",
        ),
        ("libs/a.jar", ""),
        ("src/main/java/p/A.java", SOURCE),
    ]) else {
        return;
    };
    let report = report(&config, ".");
    assert!(report.contains("a.jar"), "{report}");
    assert!(report.contains("(main"), "{report}");
}

/// A configuration that fails as a whole is one dependency, however many
/// Gradle APIs hit the failure.
#[test]
fn a_configuration_that_fails_to_resolve_is_reported_once() {
    let Some((_tmp, _root, config)) = sync_build(&[
        ("settings.gradle", "rootProject.name = 'p'\n"),
        (
            "build.gradle",
            "plugins { id 'java' }\n\
             configurations.compileClasspath.incoming.beforeResolve {\n\
               throw new GradleException('refused')\n\
             }\n",
        ),
        ("src/main/java/p/A.java", SOURCE),
    ]) else {
        return;
    };
    let report = report(&config, ".");
    assert!(
        report.starts_with("module :: 1 unresolved or skipped dependency: "),
        "{report}"
    );
    assert!(
        report.contains("compileClasspath resolution (main"),
        "{report}"
    );
}

/// An unresolvable annotation processor costs its module that processor
/// only: the model is written, with the other modules and processors.
#[test]
fn an_unresolvable_annotation_processor_keeps_the_model() {
    let Some((_tmp, root, config)) = sync_build(&[
        (
            "settings.gradle",
            "rootProject.name = 'p'\ninclude 'healthy', 'broken'\n",
        ),
        ("healthy/build.gradle", "plugins { id 'java' }\n"),
        ("healthy/src/main/java/p/A.java", SOURCE),
        (
            "broken/build.gradle",
            "plugins { id 'java' }\n\
             dependencies { annotationProcessor files('libs/p.jar')\n\
             annotationProcessor 'org.missing:processor:1.0' }\n",
        ),
        ("broken/libs/p.jar", ""),
        ("broken/src/main/java/p/A.java", SOURCE),
    ]) else {
        return;
    };
    let report = report(&config, ".");
    assert_eq!(report.lines().count(), 1, "{report}");
    assert!(report.starts_with("module :broken: 1 "), "{report}");
    assert!(
        report.contains("org.missing:processor:1.0 (annotationProcessor"),
        "{report}"
    );
    assert!(config.modules.iter().any(|m| m.id == ":healthy"));
    let broken = config.modules.iter().find(|m| m.id == ":broken").unwrap();
    let args = broken.compilations[0].java_compiler_args.as_ref().unwrap();
    let jar = root.join("broken/libs/p.jar");
    assert!(
        args.iter().any(|a| Path::new(a) == jar),
        "the processor path lost p.jar: {args:?}"
    );
}

/// A Kotlin Multiplatform module, which has no `java` source sets, reports
/// its unresolved modules and missing files.
#[test]
fn a_kotlin_multiplatform_module_reports_what_it_lacks() {
    let Some((_tmp, root, config)) = sync_build(&[
        ("settings.gradle", "rootProject.name = 'p'\n"),
        (
            "build.gradle",
            "configurations { jvmMainCompileClasspath }\n\
             repositories { maven { url = uri('no-repository') } }\n\
             dependencies {\n\
               jvmMainCompileClasspath 'org.missing:lib:1.0'\n\
               jvmMainCompileClasspath files('libs/a.jar', 'libs/gone.jar')\n\
             }\n\
             def main = new Expando(name: 'jvmMain', dependsOn: [],\n\
               kotlin: new Expando(srcDirs: [file('src/jvmMain/kotlin')]))\n\
             extensions.add('kotlin',\n\
               new Expando(kotlinPluginVersion: '1.9.25', sourceSets: [main]))\n",
        ),
        ("libs/a.jar", ""),
        ("src/jvmMain/kotlin/A.kt", "class A\n"),
    ]) else {
        return;
    };
    let report = report(&config, ".");
    assert!(report.contains("org.missing:lib:1.0 (jvmMain"), "{report}");
    assert!(report.contains("gone.jar (jvmMain)"), "{report}");
    assert!(has_jar(&config, &root.join("libs/a.jar")), "{report}");
}

/// An Android module reports missing files, from a compile task's classpath
/// and from the lenient fallback alike.
#[test]
fn an_android_module_reports_missing_files() {
    let Some((_tmp, _root, config)) = sync_build(&[
        ("settings.gradle", "rootProject.name = 'p'\n"),
        (
            "build.gradle",
            "def set = { n -> new Expando(name: n,\n\
               java: new Expando(srcDirs: [file(\"src/$n/java\")])) }\n\
             extensions.add('android',\n\
               new Expando(sourceSets: [set('main'), set('test')], bootClasspath: []))\n\
             configurations { debugUnitTestCompileClasspath }\n\
             dependencies { debugUnitTestCompileClasspath files('libs/fallback-gone.jar') }\n\
             tasks.register('compileDebugJavaWithJavac') {\n\
               ext.classpath = files('libs/task-gone.jar')\n\
             }\n",
        ),
        ("src/main/java/p/A.java", SOURCE),
        ("src/test/java/p/ATest.java", "package p; class ATest {}\n"),
    ]) else {
        return;
    };
    let report = report(&config, ".");
    assert!(report.contains("task-gone.jar (main)"), "{report}");
    assert!(report.contains("fallback-gone.jar (test)"), "{report}");
}

/// The report of `buildSrc`'s own sync reaches the model at its path.
#[test]
fn a_report_from_build_src_names_build_src() {
    let Some((_tmp, _root, config)) = sync_build(&[
        ("settings.gradle", "rootProject.name = 'p'\n"),
        ("build.gradle", "plugins { id 'java' }\n"),
        ("src/main/java/p/A.java", SOURCE),
        (
            "buildSrc/build.gradle",
            "plugins { id 'java' }\n\
             repositories { maven { url = uri('no-repository') } }\n\
             dependencies { testImplementation 'org.missing:lib:1.0' }\n",
        ),
        ("buildSrc/src/main/java/p/B.java", "package p; class B {}\n"),
        (
            "buildSrc/src/test/java/p/BTest.java",
            "package p; class BTest {}\n",
        ),
    ]) else {
        return;
    };
    let report = report(&config, "buildSrc");
    assert!(report.contains("org.missing:lib:1.0 (test"), "{report}");
}

/// A dependency on an included build that is not built is a gap in the
/// classpath, and is named as that.
#[test]
fn an_unbuilt_included_build_is_named_as_unbuilt() {
    let Some((_tmp, _root, config)) = sync_build(&[
        (
            "settings.gradle",
            "rootProject.name = 'p'\nincludeBuild('lib')\n",
        ),
        (
            "build.gradle",
            "plugins { id 'java' }\ndependencies { implementation 'org.example:lib:1.0' }\n",
        ),
        ("src/main/java/p/A.java", SOURCE),
        ("lib/settings.gradle", "rootProject.name = 'lib'\n"),
        (
            "lib/build.gradle",
            "plugins { id 'java-library' }\ngroup = 'org.example'\nversion = '1.0'\n",
        ),
        (
            "lib/src/main/java/q/B.java",
            "package q; public class B {}\n",
        ),
    ]) else {
        return;
    };
    let report = report(&config, ".");
    assert!(
        report.contains("unbuilt output of included build lib: "),
        "{report}"
    );
}

/// A build that fails on deprecation warnings, as Elasticsearch's do, is not
/// recorded as failed for what Vlie's own tasks do.
#[test]
fn a_build_failing_on_deprecations_syncs_completely() {
    let Some((_tmp, _root, config)) = sync_build(&[
        ("settings.gradle", "rootProject.name = 'p'\n"),
        ("gradle.properties", "org.gradle.warning.mode=fail\n"),
        ("build.gradle", "plugins { id 'java' }\n"),
        ("src/main/java/p/A.java", SOURCE),
    ]) else {
        return;
    };
    assert!(config.is_complete(), "{:?}", config.failed_builds);
}

/// Every source set's processor configuration is reported, with its
/// unresolved modules and missing files.
#[test]
fn every_processor_configuration_reports_what_it_lacks() {
    let Some((_tmp, _root, config)) = sync_build(&[
        ("settings.gradle", "rootProject.name = 'p'\n"),
        (
            "build.gradle",
            "plugins { id 'java' }\n\
             repositories { maven { url = uri('no-repository') } }\n\
             dependencies {\n\
               annotationProcessor files('libs/gone.jar')\n\
               testAnnotationProcessor 'org.missing:p:1'\n\
             }\n",
        ),
        ("src/main/java/p/A.java", SOURCE),
        ("src/test/java/p/ATest.java", "package p; class ATest {}\n"),
    ]) else {
        return;
    };
    let report = report(&config, ".");
    assert!(
        report.contains("org.missing:p:1 (testAnnotationProcessor"),
        "{report}"
    );
    assert!(report.contains("gone.jar (annotationProcessor"), "{report}");
}

/// A compile task whose classpath is not the source set's configuration
/// reports what that classpath lacks and keeps what it has.
#[test]
fn a_custom_compile_classpath_reports_what_it_lacks() {
    let Some((_tmp, root, config)) = sync_build(&[
        ("settings.gradle", "rootProject.name = 'p'\n"),
        (
            "build.gradle",
            "plugins { id 'java' }\n\
             repositories { maven { url = uri('no-repository') } }\n\
             configurations { special }\n\
             dependencies { special 'org.missing:lib:1.0'\n\
               special files('libs/a.jar', 'libs/gone.jar') }\n\
             compileJava.classpath = configurations.special\n",
        ),
        ("libs/a.jar", ""),
        ("src/main/java/p/A.java", SOURCE),
    ]) else {
        return;
    };
    let report = report(&config, ".");
    assert!(report.contains("org.missing:lib:1.0 (main"), "{report}");
    assert!(report.contains("gone.jar (main"), "{report}");
    assert!(has_jar(&config, &root.join("libs/a.jar")), "{report}");
}

/// A sibling project's unbuilt jar outside its build directory is this
/// build's output, not a missing file.
#[test]
fn an_unbuilt_jar_outside_the_build_directory_is_not_missing() {
    let Some((_tmp, _root, config)) = sync_build(&[
        (
            "settings.gradle",
            "rootProject.name = 'p'\ninclude 'lib', 'app'\n",
        ),
        (
            "lib/build.gradle",
            "plugins { id 'java' }\njar.destinationDirectory = file('dist')\n",
        ),
        (
            "lib/src/main/java/q/B.java",
            "package q; public class B {}\n",
        ),
        (
            "app/build.gradle",
            "plugins { id 'java' }\n\
             dependencies { implementation project(':lib') }\n\
             configurations.compileClasspath.attributes.attribute(\
             LibraryElements.LIBRARY_ELEMENTS_ATTRIBUTE, \
             objects.named(LibraryElements, LibraryElements.JAR))\n",
        ),
        ("app/src/main/java/p/A.java", SOURCE),
    ]) else {
        return;
    };
    assert!(config.is_complete(), "{:?}", config.failed_builds);
}

/// A compile argument that throws is reported, and the model is written.
#[test]
fn a_compile_argument_that_throws_is_reported() {
    let Some((_tmp, _root, config)) = sync_build(&[
        ("settings.gradle", "rootProject.name = 'p'\n"),
        (
            "build.gradle",
            "plugins { id 'java' }\n\
             compileJava.options.compilerArgs.add(new Object() {\n\
               String toString() { throw new GradleException('boom') }\n\
             })\n",
        ),
        ("src/main/java/p/A.java", SOURCE),
    ]) else {
        return;
    };
    let report = report(&config, ".");
    assert!(report.contains("compileJava resolution (main"), "{report}");
}

/// Only the build the user synced says which included builds are outside it:
/// a nested build's sibling is the enclosing build's to model.
#[test]
fn only_the_outer_build_warns_of_an_included_build_outside_it() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap().join("p");
    for (path, text) in [
        ("settings.gradle", "includeBuild('../outside')\n"),
        ("../outside/settings.gradle", ""),
        ("tools/settings.gradle", "includeBuild('../lib')\n"),
        ("lib/settings.gradle", ""),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let warnings = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = warnings.clone();
    let mut options = SyncOptions::new(root.clone())
        .with_progress(move |line| sink.lock().push(line.to_string()));
    options.offline = true;
    options = options.with_trust_policy(crate::TrustPolicy::ClientTrusted);
    crate::sync::sync(&root, &options).unwrap();
    let outside: Vec<String> = warnings
        .lock()
        .iter()
        .filter(|line| line.contains("outside the project"))
        .cloned()
        .collect();
    assert_eq!(outside.len(), 1, "{outside:?}");
    assert!(outside[0].contains("outside"), "{outside:?}");
    assert!(!outside[0].contains("lib"), "{outside:?}");
}
