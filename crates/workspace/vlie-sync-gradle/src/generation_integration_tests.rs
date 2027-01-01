// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle generation integration tests.

#[cfg(unix)]
use std::path::PathBuf;

use super::*;
use vlie_fixtures::testing::lacks;

/// Syncs a Gradle build and returns its model with the warnings reported.
fn sync_with_warnings(root: &Path) -> (ProjectConfig, Vec<String>) {
    let warnings = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&warnings);
    let mut options = SyncOptions::new(root.to_path_buf()).with_progress(move |line| {
        sink.lock().push(line.to_owned());
    });
    options.offline = true;
    let config = sync_gradle(root, &options).unwrap();
    let reported = warnings.lock().clone();
    (config, reported)
}

fn has_generated_root(config: &ProjectConfig, path: &str) -> bool {
    config
        .modules
        .iter()
        .any(|m| m.source_roots.iter().any(|r| r.path == path && r.generated))
}

/// Looking up generator tasks must realize only those tasks: an
/// unrelated lazily registered task that throws on creation must not
/// fail `vlieGenerate`, and the generated root is in the model.
#[test]
fn a_broken_unrelated_task_does_not_fail_source_generation() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(root.join("settings.gradle"), "rootProject.name = 'broken'").unwrap();
    std::fs::write(
        root.join("build.gradle"),
        r#"plugins { id 'java' }
        tasks.register('boom') { throw new GradleException('boom') }
        def gen = tasks.register('genSources') {
            def out = file('build/generated/gen')
            outputs.dir(out)
            doLast { out.mkdirs(); new File(out, 'Gen.java').text = 'class Gen {}' }
        }
        sourceSets.main.java.srcDir(gen)"#,
    )
    .unwrap();
    let (config, warnings) = sync_with_warnings(&root);
    assert!(root.join("build/generated/gen/Gen.java").is_file());
    assert!(has_generated_root(&config, "build/generated/gen"));
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// A generator task that throws on creation, found by name, and a
/// source directory producer that cannot be created, sharing its set
/// with a working one, each drop only themselves: the other generators run, the model is written, and the
/// failures are reported by project path and name.
#[test]
fn a_generator_that_cannot_be_created_is_reported_and_the_others_run() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(root.join("settings.gradle"), "rootProject.name = 'broken'").unwrap();
    std::fs::write(
        root.join("build.gradle"),
        r#"plugins { id 'java' }
        tasks.register('kspKotlin') { throw new GradleException('ksp is broken') }
        tasks.register('kaptKotlin') {
            def out = file('build/generated/kapt')
            outputs.dir(out)
            doLast { out.mkdirs(); new File(out, 'Kapt.java').text = 'class Kapt {}' }
        }
        def good = tasks.register('goodGen') {
            def out = file('build/generated/good')
            outputs.dir(out)
            doLast { out.mkdirs(); new File(out, 'Good.java').text = 'class Good {}' }
        }
        def bad = tasks.register('badGen') { throw new GradleException('gen is broken') }
        sourceSets.main.java.srcDir(good)
        sourceSets.main.java.srcDir(files('build/generated/bad').builtBy(bad))"#,
    )
    .unwrap();
    let (config, warnings) = sync_with_warnings(&root);
    assert!(root.join("build/generated/kapt/Kapt.java").is_file());
    assert!(root.join("build/generated/good/Good.java").is_file());
    assert!(has_generated_root(&config, "build/generated/good"));
    assert!(
        warnings
            .iter()
            .any(|w| w.contains(":kspKotlin") && w.contains("cannot be created")),
        "{warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("main source set") && w.contains(":badGen")),
        "{warnings:?}"
    );
}

/// A generator that cannot be created fails the plan of every compile
/// task that reads it: of a source set with a processor, and of a
/// project that compiles against one. Those tasks alone are left out, so
/// a working generator beside the broken one and a `dependsOn`
/// prerequisite still run.
#[test]
fn a_compile_task_reading_a_broken_generator_is_left_out_of_generation() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'broken'\ninclude 'app'",
    )
    .unwrap();
    std::fs::write(
        root.join("build.gradle"),
        r#"plugins { id 'java' }
        dependencies { annotationProcessor files('libs/proc.jar') }
        def good = tasks.register('goodGen') {
            def out = file('build/generated/good')
            outputs.dir(out)
            doLast { out.mkdirs(); new File(out, 'Good.java').text = 'class Good {}' }
        }
        def bad = tasks.register('badGen') { throw new GradleException('gen is broken') }
        def stub = tasks.register('extractStub') {
            def out = layout.buildDirectory.file('stub.jar')
            outputs.file(out)
            doLast { out.get().asFile.text = '' }
        }
        tasks.named('compileJava') { dependsOn stub }
        sourceSets.main.java.srcDir(good)
        sourceSets.main.java.srcDir(files('build/generated/bad').builtBy(bad))"#,
    )
    .unwrap();
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::write(
        root.join("app/build.gradle"),
        "plugins { id 'java' }\n\
         dependencies { implementation project(':'); annotationProcessor files('p.jar') }\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("libs")).unwrap();
    std::fs::write(root.join("libs/proc.jar"), "").unwrap();
    std::fs::write(root.join("app/p.jar"), "").unwrap();
    let (config, warnings) = sync_with_warnings(&root);
    assert!(
        root.join("build/generated/good/Good.java").is_file(),
        "{warnings:?}"
    );
    assert!(root.join("build/stub.jar").is_file(), "{warnings:?}");
    assert!(has_generated_root(&config, "build/generated/good"));
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("left out task :compileJava") && w.contains(":badGen")),
        "{warnings:?}"
    );
    let distinct: rustc_hash::FxHashSet<&String> = warnings.iter().collect();
    assert_eq!(distinct.len(), warnings.len(), "{warnings:?}");
}

/// The retry without native plugins runs the same configuration again,
/// so it writes the same generator warnings: each is reported once.
#[cfg(unix)]
#[test]
fn the_native_codegen_retry_reports_a_generator_warning_once() {
    let tmp = tempfile::tempdir().unwrap();
    let gradle = tmp.path().join("gradle");
    vlie_test_support::write_executable(
        &gradle,
        "#!/bin/sh\n\
         echo 'vlie-generator-warning: source generator :bad cannot be created' >&2\n\
         case \"$*\" in *vlieSkipNativeCodegen*) exit 0 ;; esac\n\
         echo 'vlie-native-codegen: :generateProto grpc' >&2\n\
         exit 1\n",
    )
    .unwrap();
    let warnings = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&warnings);
    let options = SyncOptions::new(tmp.path().to_path_buf()).with_progress(move |line| {
        sink.lock().push(line.to_owned());
    });
    let mut args = vec![PathBuf::from("vlieProjectModel")];
    let mut gen_state = GenerationState::default();
    for _ in 0..2 {
        run_generation(&gradle, &mut args, tmp.path(), "", &options, &mut gen_state).unwrap();
    }
    let warnings = warnings.lock();
    let generator = warnings.iter().filter(|w| w.contains(":bad")).count();
    assert_eq!(generator, 1, "{warnings:?}");
    assert!(gen_state.outcome.failed_modules.contains(&":".to_owned()));
    assert!(
        gen_state
            .outcome
            .failed_compilations
            .contains(&(":".to_owned(), "main".to_owned())),
        "missing protoc plugin retry must keep the affected compilation marked incomplete: {:?}",
        gen_state.outcome
    );
}

/// An Android library's unit-test compile task depends on a packaging task
/// that bundles the main compilation. `vlieGenerate` must not treat that
/// packaging task as a source generator: doing so compiles broken main
/// sources during generation and marks the synced model incomplete.
#[test]
fn android_unit_test_packaging_prerequisite_does_not_compile_broken_main_sources() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("sdk/platforms/android-36")).unwrap();
    std::fs::write(root.join("sdk/platforms/android-36/android.jar"), "").unwrap();
    std::fs::create_dir_all(root.join("src/main/java/example")).unwrap();
    std::fs::write(
        root.join("src/main/java/example/App.java"),
        "package example;\npublic class App { int broken = \"wrong\"; }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'android-acceptance'\n",
    )
    .unwrap();
    std::fs::write(
        root.join("build.gradle"),
        r#"
        def javaMain = new Expando(name: 'main', java: new Expando(srcDirs: [file('src/main/java')]))
        extensions.add('android', new Expando(
            sourceSets: [javaMain],
            compileSdk: 36,
            sdkDirectory: file('sdk'),
            bootClasspath: [],
        ))
        def genR = tasks.register('generateDebugRFile') {
            def out = file('build/generated/r/R.txt')
            outputs.file(out)
            doLast {
                out.parentFile.mkdirs()
                out.text = 'ok'
            }
        }
        def compileMain = tasks.register('compileDebugJavaWithJavac', JavaCompile) {
            dependsOn genR
            source = fileTree('src/main/java')
            classpath = files()
            destinationDirectory = layout.buildDirectory.dir('intermediates/javac/debug/classes')
        }
        def bundleMain = tasks.register('bundleLibCompileToJarDebug') {
            dependsOn compileMain
            def out = layout.buildDirectory.file('intermediates/compile_library_classes_jar/debug/classes.jar')
            outputs.file(out)
            doLast {
                out.get().asFile.parentFile.mkdirs()
                out.get().asFile.text = ''
            }
        }
        tasks.register('compileDebugUnitTestJavaWithJavac', JavaCompile) {
            dependsOn bundleMain
            source = files()
            classpath = files(bundleMain)
            destinationDirectory = layout.buildDirectory.dir('intermediates/javac/debugUnitTest/classes')
        }
        "#,
    )
    .unwrap();
    let (config, warnings) = sync_with_warnings(&root);
    assert!(
        root.join("build/generated/r/R.txt").is_file(),
        "real Android generator task must still run during vlieGenerate"
    );
    assert!(
        config.is_complete(),
        "sync must remain complete when main sources have compile errors: {:?} (warnings: {warnings:?})",
        config.failed_builds
    );
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// Sibling of Android `vlieGenerate` prerequisite filtering: `vliePrepareClasspath`
/// must not schedule a Kotlin library producer that transitively depends on a
/// compile task, or broken main sources fail the model run.
#[test]
fn prepare_classpath_skips_kotlin_library_producer_that_compiles_sources() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("sdk/platforms/android-36")).unwrap();
    std::fs::write(root.join("sdk/platforms/android-36/android.jar"), "").unwrap();
    std::fs::create_dir_all(root.join("src/main/java/example")).unwrap();
    std::fs::write(
        root.join("src/main/java/example/App.java"),
        "package example;\npublic class App { int broken = \"wrong\"; }\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("src/test/kotlin/example")).unwrap();
    std::fs::write(
        root.join("src/test/kotlin/example/AppTest.kt"),
        "package example\nclass AppTest\n",
    )
    .unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'android-prepare-classpath'\n",
    )
    .unwrap();
    std::fs::write(
        root.join("build.gradle"),
        r#"
        def javaMain = new Expando(name: 'main', java: new Expando(srcDirs: [file('src/main/java')]))
        extensions.add('android', new Expando(
            sourceSets: [javaMain],
            compileSdk: 36,
            sdkDirectory: file('sdk'),
            bootClasspath: [],
        ))
        def compileMain = tasks.register('compileDebugJavaWithJavac', JavaCompile) {
            source = fileTree('src/main/java')
            classpath = files()
            destinationDirectory = layout.buildDirectory.dir('intermediates/javac/debug/classes')
        }
        def bundleMain = tasks.register('bundleLibCompileToJarDebug') {
            dependsOn compileMain
            def out = layout.buildDirectory.file('intermediates/compile_library_classes_jar/debug/classes.jar')
            outputs.file(out)
            doLast {
                out.get().asFile.parentFile.mkdirs()
                out.get().asFile.text = ''
            }
        }
        def prepLib = tasks.register('prepareExternalLib') {
            def out = layout.buildDirectory.file('prepared/ext.jar')
            outputs.file(out)
            doLast {
                out.get().asFile.parentFile.mkdirs()
                out.get().asFile.text = ''
            }
        }
        def testKotlin = tasks.register('compileTestKotlin') {
            ext.libraries = files(bundleMain, prepLib)
        }
        def testSet = new Expando(name: 'test', dependsOn: [], kotlin: new Expando(srcDirs: [file('src/test/kotlin')]))
        extensions.add('kotlin', new Expando(
            sourceSets: [testSet],
            targets: [new Expando(platformType: 'androidJvm', compilations: [
                new Expando(defaultSourceSet: testSet, compileTaskProvider: testKotlin, allKotlinSourceSets: [testSet])
            ])],
        ))
        "#,
    )
    .unwrap();
    let (config, warnings) = sync_with_warnings(&root);
    assert!(
        root.join("build/prepared/ext.jar").is_file(),
        "non-compiling library producer must still run during vliePrepareClasspath"
    );
    assert!(
        config.is_complete(),
        "vliePrepareClasspath must not compile broken main sources: {:?} (warnings: {warnings:?})",
        config.failed_builds
    );
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// An Android source generator whose tool or inputs come from another
/// project's compile task must still run during `vlieGenerate`.
#[test]
fn android_generator_depending_on_another_project_compile_still_runs() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("sdk/platforms/android-36")).unwrap();
    std::fs::write(root.join("sdk/platforms/android-36/android.jar"), "").unwrap();
    std::fs::create_dir_all(root.join("codegen/src/main/java/codegen")).unwrap();
    std::fs::write(
        root.join("codegen/src/main/java/codegen/Tool.java"),
        "package codegen;\npublic class Tool {}\n",
    )
    .unwrap();
    std::fs::write(root.join("codegen/build.gradle"), "plugins { id 'java' }\n").unwrap();
    std::fs::create_dir_all(root.join("src/main/java/example")).unwrap();
    std::fs::write(
        root.join("src/main/java/example/App.java"),
        "package example;\npublic class App {}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'android-codegen'\ninclude 'codegen'\n",
    )
    .unwrap();
    std::fs::write(
        root.join("build.gradle"),
        r#"
        evaluationDependsOn(':codegen')
        def javaMain = new Expando(name: 'main', java: new Expando(srcDirs: [file('src/main/java')]))
        extensions.add('android', new Expando(
            sourceSets: [javaMain],
            compileSdk: 36,
            sdkDirectory: file('sdk'),
            bootClasspath: [],
        ))
        def gen = tasks.register('generateDebugProto') {
            dependsOn project(':codegen').tasks.named('compileJava')
            def out = file('build/generated/source/proto/debug/java')
            outputs.dir(out)
            doLast {
                out.mkdirs()
                new File(out, 'Generated.java').text = 'package example; public class Generated {}'
            }
        }
        tasks.register('compileDebugJavaWithJavac', JavaCompile) {
            dependsOn gen
            source = fileTree('src/main/java')
            source(gen)
            classpath = files()
            destinationDirectory = layout.buildDirectory.dir('intermediates/javac/debug/classes')
        }
        "#,
    )
    .unwrap();
    let (config, warnings) = sync_with_warnings(&root);
    assert!(
        root.join("build/generated/source/proto/debug/java/Generated.java")
            .is_file(),
        "Android generator depending on :codegen:compileJava must run"
    );
    assert!(
        config.is_complete(),
        "sync must be complete: {:?} (warnings: {warnings:?})",
        config.failed_builds
    );
    assert!(warnings.is_empty(), "{warnings:?}");
}

/// A broken transitive dependency on one Android compile prerequisite must
/// report a generator warning, mark the compilation incomplete, and still
/// run working sibling generators.
#[test]
fn android_broken_prerequisite_reports_warning_and_keeps_working_generator() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("sdk/platforms/android-36")).unwrap();
    std::fs::write(root.join("sdk/platforms/android-36/android.jar"), "").unwrap();
    std::fs::create_dir_all(root.join("src/main/java/example")).unwrap();
    std::fs::write(
        root.join("src/main/java/example/App.java"),
        "package example;\npublic class App {}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'android-broken-dep'\n",
    )
    .unwrap();
    std::fs::write(
        root.join("build.gradle"),
        r#"
        def javaMain = new Expando(name: 'main', java: new Expando(srcDirs: [file('src/main/java')]))
        extensions.add('android', new Expando(
            sourceSets: [javaMain],
            compileSdk: 36,
            sdkDirectory: file('sdk'),
            bootClasspath: [],
        ))
        def brokenLeaf = tasks.register('brokenLeaf') {
            throw new GradleException('broken transitive generator')
        }
        def brokenWrapper = tasks.register('brokenWrapper') {
            dependsOn brokenLeaf
        }
        def workingGen = tasks.register('generateDebugRFile') {
            def out = file('build/generated/r/R.txt')
            outputs.file(out)
            doLast {
                out.parentFile.mkdirs()
                out.text = 'ok'
            }
        }
        tasks.register('compileDebugJavaWithJavac', JavaCompile) {
            dependsOn brokenWrapper, workingGen
            source = fileTree('src/main/java')
            classpath = files()
            destinationDirectory = layout.buildDirectory.dir('intermediates/javac/debug/classes')
        }
        "#,
    )
    .unwrap();
    let (config, warnings) = sync_with_warnings(&root);
    assert!(
        root.join("build/generated/r/R.txt").is_file(),
        "working sibling generator must still run when another prerequisite has a broken transitive dep"
    );
    assert!(
        !config.is_complete(),
        "broken prerequisite must mark the model incomplete"
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("prerequisites of the main source set's Java compile task")),
        "{warnings:?}"
    );
}
