// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle compiler tests.

use std::path::{Path, PathBuf};

use super::{sync_gradle, sync_gradle_full};
use vlie_sync_core::{ProjectConfig, SyncOptions};
use vlie_test_support::lacks;
use vlie_sync_core::config::ModuleConfig;

/// REQ-9761: an archive another project builds for a compile classpath,
/// as elasticsearch's shadow jar of the opensaml security API, is built
/// during the sync, so javac and Vlie read it. Needs `gradle` on `PATH`,
/// as the tests above do.
#[test]
fn an_archive_another_project_builds_for_a_classpath_is_built() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |p: &str, text: &str| {
        let path = root.join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "settings.gradle",
        "rootProject.name = 'p'\ninclude 'lib', 'app'\n",
    );
    write(
        "lib/build.gradle",
        "plugins { id 'java' }\n\
         tasks.register('fatJar', Jar) { archiveFileName = 'fat.jar'; from sourceSets.main.output }\n",
    );
    write(
        "lib/src/main/java/l/L.java",
        "package l; public class L {}\n",
    );
    write(
        "app/build.gradle",
        "plugins { id 'java' }\n\
         evaluationDependsOn(':lib')\n\
         def fat = rootProject.project(':lib').tasks.named('fatJar')\n\
         dependencies { implementation files(fat) }\n",
    );
    write(
        "app/src/main/java/a/A.java",
        "package a; class A { l.L l; }\n",
    );

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    sync_gradle(&root, &options).unwrap();
    assert!(root.join("lib/build/libs/fat.jar").is_file());
}

/// REQ-9761: a task of the project that writes a file the compile task
/// reads, and compiles nothing, runs during the sync, as elasticsearch
/// extracts the stub its argument provider patches into `java.base`.
/// Needs `gradle` on `PATH`, as the tests above do.
#[test]
fn a_compile_tasks_input_task_runs() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |p: &str, text: &str| {
        let path = root.join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    // Both generation and model extraction must use the fixture's own
    // Gradle home, even when the parent process exports GRADLE_USER_HOME.
    write(
        "settings.gradle",
        "rootProject.name = 'p'\n\
         assert gradle.gradleUserHomeDir.canonicalFile.parentFile == settingsDir.canonicalFile\n",
    );
    write(
        "build.gradle",
        "plugins { id 'java' }\n\
         def stub = tasks.register('extractStub') {\n\
           def out = layout.buildDirectory.file('stub.jar')\n\
           outputs.file(out)\n\
           doLast { out.get().asFile.text = '' }\n\
         }\n\
         tasks.named('compileJava') { dependsOn stub }\n",
    );
    write("src/main/java/p/A.java", "package p; class A {}\n");

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    sync_gradle(&root, &options).unwrap();
    assert!(root.join("build/stub.jar").is_file());
}

/// ADR-0616: a compile task's processor path reaches its compilation's
/// arguments as the `-processorpath` Gradle passes javac. Needs `gradle`
/// on `PATH`, as the tests above do.
#[test]
fn a_compile_tasks_processor_path_reaches_its_arguments() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |p: &str, text: &str| {
        let path = root.join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("settings.gradle", "rootProject.name = 'p'\n");
    write(
        "build.gradle",
        "plugins { id 'java' }\ndependencies { testAnnotationProcessor files('libs/proc.jar') }\n",
    );
    write("libs/proc.jar", "");
    write("src/main/java/p/A.java", "package p; class A {}\n");
    write("src/test/java/p/ATest.java", "package p; class ATest {}\n");

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();
    let args = |name: &str| {
        config.modules[0]
            .compilations
            .iter()
            .find(|c| c.name == name)
            .and_then(|c| c.java_compiler_args.clone())
            .unwrap_or_default()
    };
    let processor_path = [
        "-processorpath".to_string(),
        root.join("libs/proc.jar").display().to_string(),
    ];
    assert!(
        args("test").windows(2).any(|w| w == processor_path),
        "{:?}",
        args("test")
    );
    assert!(!args("main").iter().any(|a| a == "-processorpath"));
}

/// REQ-9761: the directory an `-s` among a compile task's own arguments
/// names is where its processors write, as elasticsearch's esql compute
/// writes to `src/main/generated` through an argument provider, so it is
/// a root of the compilation. Needs `gradle` on `PATH`, as the tests
/// above do.
#[test]
fn a_compile_tasks_own_source_output_is_its_root() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |p: &str, text: &str| {
        let path = root.join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("settings.gradle", "rootProject.name = 'p'\n");
    write(
        "build.gradle",
        "plugins { id 'java' }\n\
         def gen = layout.projectDirectory.dir('src/main/generated')\n\
         tasks.named('compileJava') {\n\
           options.compilerArgumentProviders.add({ ['-s', gen.asFile.path, '-encoding', '-s', 'src/main/not-generated'] } as org.gradle.process.CommandLineArgumentProvider)\n\
         }\n",
    );
    write("src/main/java/p/A.java", "package p; class A {}\n");
    write("src/main/generated/p/G.java", "package p; class G {}\n");
    write("src/main/not-generated/p/N.java", "package p; class N {}\n");

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();
    let main = config.modules[0]
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .unwrap();
    assert!(
        main.source_roots.iter().any(|r| r == "src/main/generated"),
        "{:?}",
        main.source_roots
    );
    assert!(
        !main
            .source_roots
            .iter()
            .any(|r| r == "src/main/not-generated")
    );
}

/// REQ-9903: a source set's filter and its compile task's excludes reach
/// the source root. Needs `gradle` on `PATH`, as the test above does.
#[test]
fn a_source_sets_excludes_reach_its_root() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |p: &str, text: &str| {
        let path = root.join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("settings.gradle", "rootProject.name = 'p'\n");
    write(
        "build.gradle",
        "plugins { id 'java' }\n\
         sourceSets.main.java.exclude '**/Gen*.java'\n\
         tasks.named('compileJava') { exclude 'module-info.java' }\n",
    );
    write("src/main/java/p/A.java", "package p; class A {}\n");

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();

    let main = config.modules[0]
        .source_roots
        .iter()
        .find(|r| r.path == "src/main/java")
        .unwrap();
    assert_eq!(main.excludes, ["**/Gen*.java", "module-info.java"]);
}

/// Writes a Gradle build whose `app` module compiles with a processor that
/// reports an error on each root element, into a new temporary directory.
fn processor_project() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |p: &str, text: &str| {
        let path = root.join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "settings.gradle",
        "rootProject.name = 'p'\ninclude 'proc', 'app'\n",
    );
    write("proc/build.gradle", "plugins { id 'java' }\n");
    write(
        "proc/src/main/java/proc/Complain.java",
        "package proc;\n\
         import java.util.Set;\n\
         import javax.annotation.processing.*;\n\
         import javax.lang.model.SourceVersion;\n\
         import javax.lang.model.element.*;\n\
         @SupportedAnnotationTypes(\"*\")\n\
         public class Complain extends AbstractProcessor {\n\
         \x20   public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {\n\
         \x20       for (Element e : env.getRootElements()) {\n\
         \x20           processingEnv.getMessager().printError(\"no \" + e.getSimpleName(), e);\n\
         \x20       }\n\
         \x20       return false;\n\
         \x20   }\n\
         \x20   public SourceVersion getSupportedSourceVersion() { return SourceVersion.latest(); }\n\
         }\n",
    );
    write(
        "proc/src/main/resources/META-INF/services/javax.annotation.processing.Processor",
        "proc.Complain\n",
    );
    write(
        "app/build.gradle",
        "plugins { id 'java' }\ndependencies { annotationProcessor project(':proc') }\n",
    );
    write(
        "app/src/main/java/app/Target.java",
        "package app;\n\nclass Target {}\n",
    );

    (tmp, root)
}

/// Syncs [`processor_project`] with `mode`, with the capture plugin the
/// JDK at `java_home` builds when capturing.
fn sync_processor_project(
    java_home: &Path,
    mode: vlie_sync_core::CaptureMode,
) -> (tempfile::TempDir, PathBuf, ProjectConfig) {
    let (tmp, root) = processor_project();
    let mut options = SyncOptions::new(root.clone()).capture_mode(mode);
    options.offline = true;
    if mode == vlie_sync_core::CaptureMode::Enabled {
        let kit = vlie_sync_core::capture::CaptureKit::prepare(java_home, &options);
        options.capture = Some(kit.expect("the capture plugin didn't build"));
    }
    options = options.with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    let config = sync_gradle_full(&root, &options).unwrap();
    (tmp, root, config)
}

/// ADR-0592: the sync's compile runs with the capture plugin, and a
/// processor's `Messager` error reaches `.vlie/captured.json` with its
/// file, position and processor.
#[test]
fn a_processors_messager_error_is_captured_with_its_position() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) else {
        lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let (_tmp, root, config) =
        sync_processor_project(&java_home, vlie_sync_core::CaptureMode::Enabled);

    let captured = vlie_sync_core::capture::load_captured(&root).expect("no captured.json");
    let app = config
        .modules
        .iter()
        .find(|m| m.id.ends_with("app"))
        .unwrap();
    let compilation = captured
        .compilations
        .iter()
        .find(|c| c.module.as_deref() == Some(app.id.as_str()))
        .unwrap_or_else(|| panic!("no compilation of {}: {captured:?}", app.id));
    let error = compilation
        .diagnostics
        .iter()
        .find(|d| d.key == "compiler.err.proc.messager")
        .expect("no proc.messager");
    assert_eq!(error.message, "no Target");
    assert_eq!(error.processor.as_deref(), Some("proc.Complain"));
    assert!(
        error
            .file
            .as_deref()
            .unwrap()
            .ends_with("app/src/main/java/app/Target.java")
    );
    assert_eq!((error.line, error.column), (3, 1));
}

/// REQ-6951: a sync with capture off imports the model a capturing sync
/// imports, from the same compile, and records that capture is off.
#[test]
fn a_gradle_sync_with_capture_off_imports_the_same_model() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) else {
        lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let (_on_tmp, on_root, on) =
        sync_processor_project(&java_home, vlie_sync_core::CaptureMode::Enabled);
    let (_off_tmp, off_root, off) =
        sync_processor_project(&java_home, vlie_sync_core::CaptureMode::Disabled);

    let model = |config: &ProjectConfig, root: &Path| {
        serde_json::to_string(&config.modules)
            .unwrap()
            .replace(&root.display().to_string(), "<root>")
    };
    assert_eq!(model(&on, &on_root), model(&off, &off_root));
    let captured = vlie_sync_core::capture::load_captured(&off_root).unwrap();
    assert!(captured.disabled && captured.compilations.is_empty());
}

/// Regression test: a JDK installed under a `mise`-managed home directory
/// must be discoverable for advertising to Gradle's toolchain resolution
/// — without this, a project requesting a Java language version other
/// The retry only fires on Gradle's own explicit message, so an unrelated
/// failure never causes a speculative re-run on a different JDK.
/// ADR-0606: the sync records a compile task forked to a
/// `forkOptions.executable`, and keeps the class name its arguments
/// pass. Needs `gradle` on `PATH`.
#[test]
fn a_forked_compile_task_is_recorded_with_its_operands() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |p: &str, text: &str| {
        let path = root.join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("settings.gradle", "rootProject.name = 'p'\n");
    write(
        "build.gradle",
        "plugins { id 'java' }\n\
         tasks.named('compileJava') {\n\
           options.fork = true\n\
           options.forkOptions.executable = '/opt/jdk/bin/javac'\n\
           options.compilerArgs << 'p.A'\n\
         }\n",
    );
    write("src/main/java/p/A.java", "package p; class A {}\n");

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();
    let main = config.modules[0]
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .unwrap();
    assert!(main.java_compiler_command_line);
    let args = main.java_compiler_args.as_deref().unwrap();
    assert_eq!(args.first().map(String::as_str), Some("p.A"), "{args:?}");
}

/// ADR-0606: a compile forked to an executable runs javac's command
/// line, so the class name operands its arguments hold stay; one run
/// through the compiler API loses them.
#[test]
fn a_command_line_compile_keeps_its_class_name_operands() {
    let mut config: ProjectConfig = serde_json::from_str(
        r#"{"version": 2, "modules": [
          {"id": ":api", "source_roots": [],
           "compiler": {"java_compiler_args": ["-proc:full", "p.A"]},
           "compilations": [{"name": "main", "source_roots": [], "scopes": [],
             "java_compiler_args": ["-proc:full", "p.A"]}]},
          {"id": ":forked", "source_roots": [],
           "compiler": {"java_compiler_args": ["-proc:full", "p.A"],
             "java_compiler_command_line": true},
           "compilations": [{"name": "main", "source_roots": [], "scopes": [],
             "java_compiler_args": ["-proc:full", "p.A"],
             "java_compiler_command_line": true}]}]}"#,
    )
    .unwrap();
    drop_javac_operands(&mut config);
    let args = |module: &ModuleConfig| {
        (
            module.compiler.as_ref().unwrap().java_compiler_args.clone(),
            module.compilations[0].java_compiler_args.clone().unwrap(),
        )
    };
    assert_eq!(
        args(&config.modules[0]),
        (
            vec!["-proc:full".to_string()],
            vec!["-proc:full".to_string()]
        )
    );
    let kept = vec!["-proc:full".to_string(), "p.A".to_string()];
    assert_eq!(args(&config.modules[1]), (kept.clone(), kept));
}

/// REQ-9985: on Gradle releases where `JavaCompile.javaCompiler` is empty
/// without an explicit toolchain (Gradle 6.7–7.x, such as functionaljava's
/// Gradle 7.4 running on JDK 17), a compilation must still record the JDK
/// home whose javac compiles it (`forkOptions.javaHome` if set, otherwise
/// the JVM running Gradle).
#[test]
fn compile_task_without_toolchain_records_the_jdk_that_compiles() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let fake_jdk = root.join("custom-jdk");
    std::fs::create_dir_all(fake_jdk.join("bin")).unwrap();
    std::fs::write(fake_jdk.join("bin/javac"), "").unwrap();
    let exec_jdk = root.join("exec-jdk");
    std::fs::create_dir_all(exec_jdk.join("bin")).unwrap();
    std::fs::write(exec_jdk.join("bin/javac"), "").unwrap();
    let write = |p: &str, text: &str| {
        let path = root.join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("settings.gradle", "rootProject.name = 'p'\n");
    write(
        "build.gradle",
        &format!(
            "plugins {{ id 'java' }}\n\
             sourceSets {{ forked; inactive; executable; both }}\n\
             tasks.withType(JavaCompile).configureEach {{\n\
               javaCompiler.convention((org.gradle.jvm.toolchain.JavaCompiler) null)\n\
             }}\n\
             tasks.named('compileForkedJava') {{\n\
               options.fork = true\n\
               options.forkOptions.javaHome = file('{jdk}')\n\
             }}\n\
             tasks.named('compileInactiveJava') {{\n\
               options.forkOptions.javaHome = file('{jdk}')\n\
             }}\n\
             tasks.named('compileExecutableJava') {{\n\
               options.fork = true\n\
               options.forkOptions.executable = '{javac}'\n\
             }}\n\
             tasks.named('compileBothJava') {{\n\
               options.fork = true\n\
               options.forkOptions.javaHome = file('{jdk}')\n\
               options.forkOptions.executable = '{javac}'\n\
             }}\n",
            jdk = fake_jdk.display(),
            javac = exec_jdk.join("bin/javac").display(),
        ),
    );
    write("src/main/java/p/A.java", "package p; class A {}\n");
    write("src/forked/java/p/F.java", "package p; class F {}\n");
    write("src/inactive/java/p/I.java", "package p; class I {}\n");
    write("src/executable/java/p/E.java", "package p; class E {}\n");
    write("src/both/java/p/B.java", "package p; class B {}\n");

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();
    let module = &config.modules[0];

    let main = module
        .effective_compilations()
        .into_iter()
        .find(|c| c.name == "main")
        .unwrap();
    assert!(
        main.java_home
            .as_deref()
            .is_some_and(|home| Path::new(home).join("bin").is_dir()),
        "expected running JVM java_home fallback, got {:?}",
        main.java_home
    );

    let home_of = |name: &str| {
        module
            .effective_compilations()
            .into_iter()
            .find(|c| c.name == name)
            .unwrap()
            .java_home
    };
    assert_eq!(
        home_of("forked").as_deref(),
        Some(fake_jdk.to_string_lossy().as_ref()),
        "a forking task compiles with forkOptions.javaHome"
    );
    assert_eq!(
        home_of("inactive"),
        main.java_home,
        "fork settings without fork leave the running JVM compiling"
    );
    assert_eq!(
        home_of("executable").as_deref(),
        Some(exec_jdk.to_string_lossy().as_ref()),
        "a forking task compiles with forkOptions.executable when no home is set"
    );
    assert_eq!(
        home_of("both").as_deref(),
        Some(fake_jdk.to_string_lossy().as_ref()),
        "Gradle models javaHome when both fork settings are supplied"
    );
}
