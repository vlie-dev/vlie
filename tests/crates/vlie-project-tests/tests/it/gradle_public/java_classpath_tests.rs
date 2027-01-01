// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle java classpath tests.

use std::path::{Path, PathBuf};

use super::sync_gradle;
use vlie_sync_core::SyncOptions;
use vlie_fixtures::testing::lacks;
use vlie_sync_core::config::ClasspathItem;
use vlie_sync_core::config::CompilationConfig;

/// A file dependency `main` and `test` both compile against, as
/// `gradleApi()` or `files(..)` is, reaches `test`'s classpath too, not
/// only the scope of the source set that pooled it first. byte-buddy's
/// Gradle plugin tests lost the Gradle API and byte-buddy that way.
///
/// Runs the real init script, so it needs `gradle` on `PATH`.
#[test]
fn a_file_dependency_reaches_every_source_set_that_compiles_against_it() {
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
        "plugins { id 'java' }\ndependencies { implementation files('libs/a.jar') }\n",
    );
    write("libs/a.jar", "");
    write("src/main/java/p/A.java", "package p; class A {}\n");
    write("src/test/java/p/ATest.java", "package p; class ATest {}\n");

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();

    let module = &config.modules[0];
    let jar = root.join("libs/a.jar");
    for name in ["main", "test"] {
        let compilation = module
            .effective_compilations()
            .into_iter()
            .find(|c| c.name == name)
            .unwrap();
        assert!(
            module
                .compilation_archives(&config, &compilation)
                .contains(&jar),
            "{name} lacks {}: {:?}",
            jar.display(),
            module.compilation_archives(&config, &compilation)
        );
    }
}

/// The `demoTests` compilation of a
/// one-project build whose `build.gradle` is `build` and whose `main` and
/// `demoTests` source sets have a class each, plus those of the extra
/// `files` given as `(path, text)`.
fn sync_demo_tests(build: &str, files: &[(&str, &str)]) -> CompilationConfig {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |p: &str, text: &str| {
        let path = root.join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("settings.gradle", "rootProject.name = 'p'\n");
    write("build.gradle", build);
    write("libs/a.jar", "");
    write("src/main/java/p/A.java", "package p; public class A {}\n");
    write("src/demo/java/d/D.java", "package d; class D { p.A a; }\n");
    for (path, text) in files {
        write(path, text);
    }
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();
    let module = &config.modules[0];
    module
        .effective_compilations()
        .into_iter()
        .find(|c| c.name == "demoTests")
        .unwrap()
}

/// The build file of a `demoTests` suite on `src/demo/java` with the
/// given `dependencies` and `extra` configuration.
fn demo_suite_build(plugins: &str, dependencies: &str, extra: &str) -> String {
    format!(
        "plugins {{ id 'java'; id 'jvm-test-suite'; {plugins} }}\n\
         dependencies {{ implementation files('libs/a.jar') }}\n\
         // The suite's default test framework has no repository to come from.\n\
         configurations.configureEach {{ exclude group: 'org.junit.jupiter' }}\n\
         testing {{ suites {{ demoTests(JvmTestSuite) {{\n\
           dependencies {{ {dependencies} }}\n\
           sources {{ java {{ srcDir('src/demo/java') }} }}\n\
         }} }} }}\n{extra}\n"
    )
}

/// A test suite that declares `implementation(project(project.path))`
/// depends on the project's `main`, as junit-pioneer's `demoTests` does,
/// though the suite's compile classpath can't be read. Needs `gradle` on
/// `PATH`, as the tests above do.
#[test]
fn a_suite_on_its_own_project_depends_on_main_without_a_readable_classpath() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let build = demo_suite_build(
        "",
        "implementation(project(project.path))",
        "tasks.named('compileDemoTestsJava') {\n\
           classpath = files({ throw new IllegalStateException('unreadable') })\n\
         }",
    );
    let demo = sync_demo_tests(&build, &[]);
    assert_eq!(demo.depends_on, ["main"]);
}

/// A suite on its own project whose project jar isn't built, which
/// fails an artifact transform that reads that jar, still reads the jars
/// that do resolve, in addition to depending on `main`.
#[test]
fn a_suite_on_its_own_unbuilt_project_reads_the_jars_that_resolve() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let build = demo_suite_build(
        "",
        "implementation(project(project.path)); implementation files('libs/a.jar')",
        "import org.gradle.api.artifacts.transform.*\n\
         abstract class ReadsJar implements TransformAction<TransformParameters.None> {\n\
           @InputArtifact abstract Provider<FileSystemLocation> getInput()\n\
           void transform(TransformOutputs outputs) {\n\
             if (!input.get().asFile.isFile()) throw new IllegalStateException('unbuilt')\n\
             outputs.file(input)\n\
           }\n\
         }\n\
         def type = Attribute.of('artifactType', String)\n\
         dependencies { registerTransform(ReadsJar) {\n\
           from.attribute(type, 'jar'); to.attribute(type, 'read-jar')\n\
         } }\n\
         configurations.demoTestsCompileClasspath.attributes {\n\
           attribute(LibraryElements.LIBRARY_ELEMENTS_ATTRIBUTE,\n\
             objects.named(LibraryElements, LibraryElements.JAR))\n\
           attribute(type, 'read-jar')\n\
         }",
    );
    let demo = sync_demo_tests(&build, &[]);
    assert_eq!(demo.depends_on, ["main"]);
    assert!(has_archive(&demo), "{:?}", demo.classpath);
}

/// A module that can't be resolved leaves a suite the jars that can.
#[test]
fn a_suite_with_an_unresolvable_module_reads_the_jars_that_resolve() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let build = demo_suite_build(
        "",
        "implementation(project(project.path)); implementation files('libs/a.jar'); \
         implementation 'no.such:module:1.0'",
        "",
    );
    let demo = sync_demo_tests(&build, &[]);
    assert_eq!(demo.depends_on, ["main"]);
    assert!(has_archive(&demo), "{:?}", demo.classpath);
}

/// `test`, and a source set that adds `main`'s output to its classpath
/// with `+=`, declare no dependency on their own project. One
/// unresolvable dependency leaves them `main`, on their ordered
/// classpath too.
#[test]
fn an_unresolvable_dependency_keeps_main_on_the_classpath() {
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
         sourceSets { extra { compileClasspath += sourceSets.main.output } }\n\
         dependencies {\n\
           testImplementation 'no.such:module:1.0'\n\
           extraImplementation 'no.such:module:1.0'\n\
         }\n",
    );
    write("src/main/java/p/A.java", "package p; public class A {}\n");
    write(
        "src/test/java/p/ATest.java",
        "package p; class ATest { A a; }\n",
    );
    write("src/extra/java/p/E.java", "package p; class E { A a; }\n");
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();

    let compilations = config.modules[0].effective_compilations();
    for name in ["test", "extra"] {
        let compilation = compilations.iter().find(|c| c.name == name).unwrap();
        assert_eq!(compilation.depends_on, ["main"], "{name}");
        assert!(
            compilation.classpath.iter().any(|item| matches!(
                item,
                ClasspathItem::Compilation { compilation, .. } if compilation == "main"
            )),
            "{name}: {:?}",
            compilation.classpath
        );
    }
}

fn has_archive(compilation: &CompilationConfig) -> bool {
    compilation
        .classpath
        .iter()
        .any(|item| matches!(item, ClasspathItem::Archive { .. }))
}

/// `apiElements` and `runtimeElements` are variants of `main`, and an
/// attribute that repeats its usage selects it; the test fixtures'
/// variants are `testFixtures`. A custom configuration or a
/// documentation variant is neither. No suite's classpath can be read.
///
/// One build holds a suite per declaration, because each sync runs a
/// cold Gradle and one sync per case outlasts the test time limit.
#[test]
fn a_suite_on_a_variant_of_its_own_project_depends_on_its_compilation() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let target = |name: &str| format!("targetConfiguration = '{name}'");
    let attribute = |key: &str, kind: &str, value: &str| {
        format!("attributes {{ attribute({kind}.{key}, objects.named({kind}, '{value}')) }}")
    };
    let cases: [(&str, String, &[&str]); 6] = [
        ("api", target("apiElements"), &["main"]),
        ("runtime", target("runtimeElements"), &["main"]),
        (
            "fixtures",
            target("testFixturesApiElements"),
            &["testFixtures"],
        ),
        (
            "usage",
            attribute("USAGE_ATTRIBUTE", "Usage", "java-api"),
            &["main"],
        ),
        ("custom", target("custom"), &[]),
        (
            "docs",
            attribute("CATEGORY_ATTRIBUTE", "Category", "documentation"),
            &[],
        ),
    ];

    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |p: &str, text: &str| {
        let path = root.join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let suites: String = cases
        .iter()
        .map(|(suite, configure, _)| {
            format!(
                "{suite}(JvmTestSuite) {{\n\
                   dependencies {{ implementation(project(project.path)) {{ {configure} }} }}\n\
                   sources {{ java {{ srcDir('src/{suite}/java') }} }}\n\
                   targets.configureEach {{\n\
                     tasks.named(sources.compileJavaTaskName) {{\n\
                       classpath = files({{ throw new IllegalStateException('unreadable') }})\n\
                     }}\n\
                   }}\n\
                 }}\n"
            )
        })
        .collect();
    write("settings.gradle", "rootProject.name = 'p'\n");
    write(
        "build.gradle",
        &format!(
            "plugins {{ id 'java'; id 'jvm-test-suite'; id 'java-test-fixtures' }}\n\
             // A suite's default test framework has no repository to come from.\n\
             configurations.configureEach {{ exclude group: 'org.junit.jupiter' }}\n\
             configurations {{ custom {{ canBeResolved = false }} }}\n\
             testing {{ suites {{\n{suites}}} }}\n"
        ),
    );
    write("src/main/java/p/A.java", "package p; public class A {}\n");
    write(
        "src/testFixtures/java/f/F.java",
        "package f; public class F {}\n",
    );
    for (suite, _, _) in &cases {
        write(
            &format!("src/{suite}/java/d/D.java"),
            "package d; class D { p.A a; }\n",
        );
    }
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();

    let compilations = config.modules[0].effective_compilations();
    for (suite, configure, expected) in &cases {
        let compilation = compilations.iter().find(|c| c.name == *suite).unwrap();
        assert_eq!(compilation.depends_on, *expected, "{suite}: {configure}");
    }
}

/// A suite on `testFixtures(project())` depends on the project's
/// `testFixtures` compilation, not on `main`, though its classpath can't
/// be read.
#[test]
fn a_suite_on_its_own_test_fixtures_depends_on_them() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let build = demo_suite_build(
        "id 'java-test-fixtures'",
        "implementation(testFixtures(project()))",
        "tasks.named('compileDemoTestsJava') {\n\
           classpath = files({ throw new IllegalStateException('unreadable') })\n\
         }",
    );
    let demo = sync_demo_tests(
        &build,
        &[(
            "src/testFixtures/java/f/F.java",
            "package f; public class F {}\n",
        )],
    );
    assert_eq!(demo.depends_on, ["testFixtures"]);
}

/// REQ-8661, REQ-1129: a dependency Gradle cannot resolve is reported once
/// for its module, naming the coordinate and the source sets it affects,
/// while the module's other dependencies and the healthy modules keep
/// theirs, and the model is incomplete. A build that resolves everything
/// reports nothing.
///
/// Runs the real init script, so it needs `gradle` on `PATH`.
#[test]
fn an_unresolvable_dependency_is_reported_once_per_module_and_the_rest_resolves() {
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
        "rootProject.name = 'p'\ninclude 'healthy', 'broken'\n",
    );
    for name in ["healthy", "broken"] {
        write(
            &format!("{name}/src/main/java/p/A.java"),
            "package p; class A {}\n",
        );
        write(
            &format!("{name}/src/test/java/p/ATest.java"),
            "package p; class ATest {}\n",
        );
        write(&format!("{name}/libs/a.jar"), "");
    }
    let build = |extra: &str| {
        format!(
            "plugins {{ id 'java' }}\nrepositories {{ maven {{ url = uri('{}') }} }}\n\
             dependencies {{ implementation files('libs/a.jar')\n{extra} }}\n",
            root.join("no-repository").display()
        )
    };
    write("healthy/build.gradle", &build(""));
    write(
        "broken/build.gradle",
        &build("implementation 'org.missing:lib:1.0'\ntestImplementation 'org.missing:other:2.0'"),
    );

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();

    assert!(!config.is_complete());
    assert_eq!(config.failed_builds.len(), 1, "{:?}", config.failed_builds);
    let report = &config.failed_builds[0];
    assert_eq!(report.path, ".");
    let lines: Vec<&str> = report.error.lines().collect();
    assert_eq!(lines.len(), 1, "one warning per module: {lines:?}");
    assert!(lines[0].starts_with("module :broken:"), "{}", lines[0]);
    assert_eq!(
        lines[0].matches("org.missing:lib:1.0 (").count(),
        1,
        "{}",
        lines[0]
    );
    assert!(
        lines[0].contains("org.missing:lib:1.0 (main, test"),
        "{}",
        lines[0]
    );
    assert!(
        lines[0].contains("org.missing:other:2.0 (test"),
        "{}",
        lines[0]
    );

    let jar = root.join("healthy/libs/a.jar");
    for id in [":healthy", ":broken"] {
        let module = config.modules.iter().find(|m| m.id == id).unwrap();
        let main = module
            .effective_compilations()
            .into_iter()
            .find(|c| c.name == "main")
            .unwrap();
        let jar = if id == ":healthy" {
            jar.clone()
        } else {
            root.join("broken/libs/a.jar")
        };
        assert!(
            module.compilation_archives(&config, &main).contains(&jar),
            "{id} lost {}",
            jar.display()
        );
    }
    let broken = config.modules.iter().find(|m| m.id == ":broken").unwrap();
    let test = broken
        .compilations
        .iter()
        .find(|c| c.name == "test")
        .unwrap();
    assert_eq!(test.depends_on, ["main"], "{test:?}");
}

/// A compile task whose classpath the build sets, as caffeine compiles
/// its generated `codeGen` set against `main`'s output and runtime
/// classpath, gives its compilation that classpath: the jars and the
/// `main` compilation, not its own empty configuration's. Needs `gradle`
/// on `PATH`, as the tests above do.
#[test]
fn a_compile_tasks_own_classpath_is_its_compilations() {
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
         dependencies { implementation files('libs/a.jar') }\n\
         sourceSets { gen }\n\
         tasks.named('compileGenJava') {\n\
           classpath = files(sourceSets.main.runtimeClasspath, sourceSets.main.output)\n\
         }\n",
    );
    write("libs/a.jar", "");
    write("src/main/java/p/A.java", "package p; class A {}\n");
    write("src/gen/java/p/G.java", "package p; class G {}\n");
    // The classes directory exists once `main` is built, as a sync after a
    // build finds it.
    std::fs::create_dir_all(root.join("build/classes/java/main")).unwrap();

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();

    let module = &config.modules[0];
    let generated = module
        .effective_compilations()
        .into_iter()
        .find(|c| c.name == "gen")
        .unwrap();
    assert_eq!(generated.depends_on, ["main"]);
    assert!(
        module
            .compilation_archives(&config, &generated)
            .contains(&root.join("libs/a.jar")),
        "{:?}",
        module.compilation_archives(&config, &generated)
    );
    // REQ-9995: the order javac gets, `main`'s output first, as
    // `main.runtimeClasspath` starts with it. REQ-9985: the JDK the task
    // compiles with.
    let main_at = generated.classpath.iter().position(|item| {
        matches!(item, ClasspathItem::Compilation { module, compilation }
            if module == ":" && compilation == "main")
    });
    let jar_at = generated.classpath.iter().position(|item| {
        matches!(item, ClasspathItem::Archive { index }
            if config.jar_pool[*index].path == root.join("libs/a.jar").to_string_lossy())
    });
    assert!(
        matches!((main_at, jar_at), (Some(m), Some(j)) if m < j),
        "{:?}",
        generated.classpath
    );
    assert!(
        generated
            .java_home
            .as_deref()
            .is_some_and(|home| Path::new(home).join("bin").is_dir()),
        "{:?}",
        generated.java_home
    );
}

/// A sibling output creates a compilation edge through a javac module
/// path option, including the short spelling and patch-module form.
/// An option consumed as the value of another option creates no edge.
#[test]
fn javac_module_path_edges_respect_option_operands() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("settings.gradle", "rootProject.name = 'p'\n");
    write(
        "build.gradle",
        r#"
plugins { id 'java' }
sourceSets {
    actualLong {}
    actualShort {}
    patched {}
    ignoredLong {}
    ignoredShort {}
}
def mainOutput = layout.buildDirectory.dir('classes/java/main').get().asFile.absolutePath
[
    actualLong: ['--module-path=' + mainOutput],
    actualShort: ['-p', mainOutput],
    patched: ['--patch-module', 'demo=' + mainOutput],
    ignoredLong: ['-encoding', '--module-path', mainOutput],
    ignoredShort: ['-encoding', '-p', mainOutput]
].each { name, args ->
    tasks.named(sourceSets[name].compileJavaTaskName) {
        classpath = files()
        options.compilerArgs.addAll(args)
    }
}
"#,
    );
    for name in [
        "main",
        "actualLong",
        "actualShort",
        "patched",
        "ignoredLong",
        "ignoredShort",
    ] {
        write(
            &format!("src/{name}/java/p/A.java"),
            "package p; class A {}\n",
        );
    }
    std::fs::create_dir_all(root.join("build/classes/java/main")).unwrap();
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();
    let compilations = &config.modules[0].compilations;
    for (name, expected) in [
        ("actualLong", &["main"][..]),
        ("actualShort", &["main"][..]),
        ("patched", &["main"][..]),
        ("ignoredLong", &[][..]),
        ("ignoredShort", &[][..]),
    ] {
        let compilation = compilations.iter().find(|c| c.name == name).unwrap();
        assert_eq!(compilation.depends_on, expected, "{compilation:?}");
    }
}

/// The javac arguments a compile task's argument providers add reach the
/// compilation, as elasticsearch's `--patch-module java.base=<stub>`
/// does, after the task's own arguments and before the `-target` and the
/// processing option `vlieJavacArgs` adds. Needs `gradle` on `PATH`, as
/// the tests above do.
#[test]
fn a_compile_tasks_provider_arguments_reach_its_compilation() {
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
           options.compilerArgs << '-Xlint:all' << '-Xplugin:ErrorProne -Xep:NullAway:ERROR'\n\
           options.compilerArgumentProviders.add({ ['--patch-module', 'java.base=/x.jar'] } as org.gradle.process.CommandLineArgumentProvider)\n\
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
    // The target is the JDK Gradle runs on, so only its option is fixed.
    let args = main.java_compiler_args.as_deref().unwrap();
    assert_eq!(
        [&args[..5], &args[6..]].concat(),
        [
            "-Xlint:all",
            "-Xplugin:ErrorProne -Xep:NullAway:ERROR",
            "--patch-module",
            "java.base=/x.jar",
            "-target",
            "-proc:none"
        ],
        "{args:?}"
    );
}

/// REQ-9985: a task forked to another JDK's `javac` compiles with that
/// JDK, as a Gradle 6.5 build on JDK 14 forks JDK 8 for source 1.6, and
/// an unforked task with the JVM running Gradle, whatever `JAVA_HOME`
/// says. The sync never runs the compile, so the forked JDK need only
/// hold the executable.
#[test]
fn a_compile_tasks_jdk_is_its_fork_executables_or_gradles_own() {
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
    let forked = root.join("jdk8");
    write("jdk8/bin/javac", "");
    write("settings.gradle", "rootProject.name = 'p'\n");
    write(
        "build.gradle",
        &format!(
            "plugins {{ id 'java' }}\n\
             tasks.named('compileTestJava') {{\n\
               options.fork = true\n\
               options.forkOptions.executable = '{}'\n\
             }}\n",
            forked.join("bin/javac").display()
        ),
    );
    write("src/main/java/p/A.java", "package p; class A {}\n");
    write("src/test/java/p/ATest.java", "package p; class ATest {}\n");

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();
    let home = |name: &str| {
        config.modules[0]
            .compilations
            .iter()
            .find(|c| c.name == name)
            .and_then(|c| c.java_home.clone())
            .map(PathBuf::from)
    };
    assert_eq!(home("test"), Some(forked));
    let running = home("main").unwrap();
    assert!(running.join("bin/javac").is_file(), "{running:?}");
    assert_ne!(running.file_name(), Some("jre".as_ref()));
}
