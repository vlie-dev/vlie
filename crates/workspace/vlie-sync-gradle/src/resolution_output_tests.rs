// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolution of unbuilt output and Gradle release compatibility.

use super::*;

/// A dependency on an included build that isn't built is named as that, and
/// a build that fails on deprecation warnings, as Elasticsearch's does, is not
/// recorded as failed for what Vlie's own tasks do.
#[test]
fn an_unbuilt_included_build_is_named() {
    let Some((_tmp, _root, config)) = sync_build(&[
        (
            "settings.gradle",
            "rootProject.name = 'p'\nincludeBuild('lib')\n",
        ),
        ("gradle.properties", "org.gradle.warning.mode=fail\n"),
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

/// A source-less project whose jar task packs `from`.
fn packing(from: &str) -> String {
    format!(
        "plugins {{ id 'java' }}\n\
         def unpack = tasks.register('unpack', Copy) {{\n\
           from 'absent'; into \"$buildDir/unpacked\" }}\n\
         jar {{ from({from}) }}\n"
    )
}

/// An Android module without the plugin, whose debug compile task reads
/// `classpath`.
fn android(source_sets: &str, classpath: &str) -> String {
    format!(
        "def set = {{ n -> new Expando(name: n,\n\
           java: new Expando(srcDirs: [file(\"src/$n/java\")])) }}\n\
         extensions.add('android',\n\
           new Expando(sourceSets: [{source_sets}], bootClasspath: []))\n\
         tasks.register('compileDebugJavaWithJavac', JavaCompile) {{\n\
           classpath = files({classpath}) }}\n"
    )
}

/// A compiling module whose `early` source set, listed before `late`, has a
/// jar task without an archive; `late` writes into `unpacked`'s build.
const BROKEN_JAR: &str = "plugins { id 'java' }\n\
             sourceSets { early; late }\n\
             tasks.register('earlyJar')\n\
             tasks.register('lateJar', Jar) {\n\
               from sourceSets.late.output; archiveBaseName = 'late'\n\
               destinationDirectory = file(\"$rootDir/unpacked/build/shared\") }\n";

/// A Kotlin module that spells its output in `unpacked`'s build with `..`. It
/// publishes a JVM API variant, as every Kotlin JVM target does.
const SPELLED: &str = "configurations.create('jvmApiElements') {\n\
               canBeResolved = false\n\
               attributes.attribute(Usage.USAGE_ATTRIBUTE,\n\
                 objects.named(Usage, Usage.JAVA_API)) }\n\
             def main = new Expando(name: 'jvmMain', dependsOn: [],\n\
               kotlin: new Expando(srcDirs: [file('src/jvmMain/kotlin')]))\n\
             def out = new File(\"$rootDir/unpacked/build/../build/shared/spelled.jar\")\n\
             def comp = new Expando(defaultSourceSet: main,\n\
               compileDependencyConfigurationName: 'none', allKotlinSourceSets: [main],\n\
               output: new Expando(classesDirs: new Expando(files: [out])))\n\
             extensions.add('kotlin', new Expando(kotlinPluginVersion: '2.1.20',\n\
               targets: [new Expando(platformType: 'jvm', compilations: [comp])],\n\
               sourceSets: [main]))\n";

/// An archive that no source root backs, absent from a source-less sibling, is
/// a gap; a sibling's output that compiling makes is not, wherever it goes.
#[test]
fn an_unbuilt_archive_of_a_source_less_sibling_is_reported() {
    let main = ("src/main/java/p/A.java", SOURCE);
    let app = |dependency: &str| {
        format!("plugins {{ id 'java' }}\ndependencies {{ implementation {dependency} }}\n")
    };
    let file = |path: &str| app(&format!("files(\"$rootDir/{path}\")"));
    let jar_of = |project: &str| file(&format!("{project}/build/libs/{project}.jar"));
    let build_dir = |path: &str| format!("layout.buildDirectory.set(file(\"$rootDir/{path}\"))\n");
    // The consumer, its producer and the absent archive.
    let gaps = [
        (
            "artifact-app",
            "platform",
            "platform/build/dist/platform.jar",
        ),
        ("file-app", "unpacked", "unpacked/build/lib/dep.jar"),
        ("zip-app", "zipped", "zipped/build/libs/zipped.jar"),
        ("copy-app", "copied", "copied/build/libs/copied.jar"),
        ("android-app", "zipped", "zipped/build/libs/zipped.jar"),
        ("outside-app", "outside", "outside/dist/outside.jar"),
        ("nested-app", "nested", "lib/build/nested/dep.jar"),
        ("resources-app", "resources", "resources/build/dist/res.jar"),
    ];
    // Each of these reads something its producer loses no class without.
    let complete = [
        ("aggregator-app", jar_of("aggregator")),
        ("class-dir-app", app("project(':aggregator')")),
        ("resources-jar-app", jar_of("resources")),
        ("lib-app", jar_of("lib")),
        ("writer-app", file("unpacked/build/shared/writer.jar")),
        ("late-app", file("unpacked/build/shared/late.jar")),
        ("spelled-app", file("unpacked/build/shared/spelled.jar")),
        ("inner-app", file("unpacked/build/inner/extra.jar")),
        (
            "intermediates-app",
            file("android-res/build/intermediates/r/R.jar"),
        ),
    ];
    let mut modules = vec![
        module(
            "platform",
            "plugins { id 'base' }\n\
             artifacts.add('default', file(\"$buildDir/dist/platform.jar\"))\n",
            &[],
        ),
        module("unpacked", "plugins { id 'base' }\n", &[]),
        module("zipped", &packing("{ zipTree('absent.zip') }"), &[]),
        module("copied", &packing("unpack"), &[]),
        module(
            "outside",
            &(packing("unpack") + "jar.destinationDirectory = file('dist')\n"),
            &[],
        ),
        module(
            "nested",
            &("plugins { id 'base' }\n".to_string() + &build_dir("lib/build/nested")),
            &[],
        ),
        module("aggregator", "plugins { id 'java-library' }\n", &[]),
        module(
            "resources",
            "plugins { id 'java' }\n",
            &[("src/main/resources/r.txt", "r")],
        ),
        module("lib", "plugins { id 'java' }\n", &[main]),
        module(
            "writer",
            "plugins { id 'java' }\n\
             jar.destinationDirectory = file(\"$rootDir/unpacked/build/shared\")\n",
            &[main],
        ),
        module(
            "inner",
            &("plugins { id 'java' }\n".to_string() + &build_dir("unpacked/build/inner")),
            &[main],
        ),
        module(
            "broken-jar",
            BROKEN_JAR,
            &[("src/late/java/p/L.java", "package p; class L {}\n")],
        ),
        module(
            "spelled",
            SPELLED,
            &[("src/jvmMain/kotlin/S.kt", "class S\n")],
        ),
        module("android-res", &android("", ""), &[]),
        module(
            "android-app",
            &android("set('main')", "\"$rootDir/zipped/build/libs/zipped.jar\""),
            &[main],
        ),
    ];
    for (id, _, path) in gaps {
        if id != "android-app" {
            let build = if id == "artifact-app" {
                app("project(':platform')")
            } else {
                file(path)
            };
            modules.push(module(id, &build, &[main]));
        }
    }
    for (id, build) in &complete {
        modules.push(module(id, build, &[main]));
    }
    let Some((_tmp, root, config)) = sync_modules(&modules) else {
        return;
    };
    let report = report(&config, ".");
    assert_eq!(report.lines().count(), gaps.len(), "{report}");
    for (id, producer, path) in gaps {
        let line = line(report, &format!(":{id}"));
        let gap = format!(
            "unbuilt output of source-less project :{producer}: {}",
            root.join(path).display()
        );
        assert!(line.contains(&gap), "{line}");
    }
    for module in &config.modules {
        let consumer = gaps.iter().any(|(id, ..)| module.id == format!(":{id}"));
        for compilation in &module.compilations {
            assert_eq!(
                compilation.classpath_incomplete,
                consumer && compilation.name == "main",
                "{} {}",
                module.id,
                compilation.name
            );
        }
    }
}

/// `buildSrc` reports under its own path, also when the build fails on
/// deprecation warnings.
#[test]
fn build_src_reports_what_it_lacks() {
    let Some((_tmp, _root, config)) = sync_build(&[
        ("settings.gradle", "rootProject.name = 'p'\n"),
        ("gradle.properties", "org.gradle.warning.mode=fail\n"),
        ("build.gradle", "plugins { id 'java' }\n"),
        ("src/main/java/p/A.java", SOURCE),
        (
            "buildSrc/build.gradle",
            "plugins { id 'java' }\n\
             repositories { maven { url = uri('no-repository') } }\n\
             dependencies { testImplementation 'org.missing:lib:1.0' }\n",
        ),
        ("buildSrc/src/main/java/p/B.java", "package p; class B {}\n"),
        ("buildSrc/src/test/java/p/BTest.java", TEST_SOURCE),
    ]) else {
        return;
    };
    let report = report(&config, "buildSrc");
    assert!(report.contains("org.missing:lib:1.0 (test"), "{report}");
}

fn assert_gradle_writes_model(mut gradle: Command) {
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'fixture'\ninclude 'groovy'\n",
    )
    .unwrap();
    std::fs::write(
        root.join("build.gradle"),
        "plugins { id 'java' }\ndependencies { implementation project(':groovy') }\n",
    )
    .unwrap();
    let source = root.join("src/main/java");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(source.join("Example.java"), "class Example {}\n").unwrap();

    let groovy_source = root.join("groovy/src/main/groovy");
    std::fs::create_dir_all(&groovy_source).unwrap();
    std::fs::write(
        root.join("groovy/build.gradle"),
        "plugins { id 'groovy' }\n",
    )
    .unwrap();
    std::fs::write(groovy_source.join("Helper.groovy"), "class Helper {}\n").unwrap();
    let groovy_output = root.join("groovy/build/classes/groovy/main");
    std::fs::create_dir_all(&groovy_output).unwrap();
    let groovy_test_source = root.join("groovy/src/test/groovy");
    std::fs::create_dir_all(&groovy_test_source).unwrap();
    std::fs::write(
        groovy_test_source.join("Unbuilt.groovy"),
        "class Unbuilt {}\n",
    )
    .unwrap();

    let script = bundled_gradle_init_script().unwrap();
    vlie_sync_core::configure_test_gradle_command(&mut gradle, &root);
    let output = gradle
        .current_dir(&root)
        .args(["--offline", "--init-script"])
        .arg(script.path())
        .arg("vlieProjectModel")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{gradle:?} exited with {}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let model: ProjectConfig =
        serde_json::from_slice(&std::fs::read(root.join(SYNC_OUTPUT)).unwrap()).unwrap();
    assert!(model.failed_builds.is_empty(), "{:?}", model.failed_builds);
    let app = model.modules.iter().find(|m| m.id == ":").unwrap();
    assert_eq!(
        Path::new(&app.source_roots[0].path),
        Path::new("src/main/java")
    );
    let main = app.compilations.iter().find(|c| c.name == "main").unwrap();
    assert_eq!(
        main.java_output.as_deref().map(Path::new),
        Some(root.join("build/classes/java/main").as_path())
    );
    let groovy = model.modules.iter().find(|m| m.id == ":groovy").unwrap();
    assert!(groovy.source_roots.is_empty());
    let producer = groovy
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .unwrap();
    assert_eq!(
        producer.java_output.as_deref().map(Path::new),
        Some(root.join("groovy/build/classes/java/main").as_path())
    );
    assert_eq!(producer.other_outputs.len(), 1);
    assert_eq!(producer.other_outputs[0].compiler, "groovyc");
    assert_eq!(Path::new(&producer.other_outputs[0].path), groovy_output);
    assert!(
        app.unanalyzed_outputs(&model, main)
            .contains(&groovy_output)
    );
    let groovy_test = groovy
        .compilations
        .iter()
        .find(|c| c.name == "test")
        .unwrap();
    let unbuilt = root.join("groovy/build/classes/groovy/test");
    assert!(!unbuilt.exists());
    assert!(
        groovy_test
            .other_outputs
            .iter()
            .any(|o| { o.compiler == "groovyc" && Path::new(&o.path) == unbuilt })
    );
}

#[test]
fn gradle_5_writes_model() {
    let gradle = std::env::var_os("VLIE_TEST_GRADLE_5");
    if lacks(
        "VLIE_TEST_GRADLE_5 pointing to Gradle 5.5.1",
        gradle.is_some(),
    ) {
        return;
    }
    let gradle = gradle.unwrap();
    let java = std::env::var_os("VLIE_TEST_JDK_11").expect("VLIE_TEST_JDK_11 for Gradle 5");
    let mut command = Command::new(gradle);
    command.env("JAVA_HOME", java);
    assert_gradle_writes_model(command);
}

#[test]
fn current_gradle_writes_model() {
    let gradle = which::which("gradle");
    if lacks("gradle on PATH", gradle.is_ok()) {
        return;
    }
    assert_gradle_writes_model(Command::new(gradle.unwrap()));
}

/// The graph readers terminate on deep chains, wide graphs with shared
/// vertices, and cycles, keeping the entries and causes they can read.
/// Probe the readers themselves because Gradle's traversal of its own
/// objects can fail before the Vlie task is reached on a cyclic graph.
#[test]
fn gradle_graph_worklists_handle_deep_wide_and_cyclic_inputs() {
    let gradle = which::which("gradle");
    if lacks("gradle on PATH", gradle.is_ok()) {
        return;
    }
    let project = tempfile::tempdir().unwrap();
    let root = project.path().canonicalize().unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'graph'\n\
         assert gradle.gradleUserHomeDir.canonicalFile == new File(settingsDir.canonicalFile, '.gradle-home')\n\
         assert System.getenv('GRADLE_RO_DEP_CACHE') == null\n",
    )
    .unwrap();
    let script = bundled_gradle_init_script().unwrap();
    let mut source = std::fs::read_to_string(script.path()).unwrap();
    source.push_str(
        r#"
class VlieProbeFile implements java.util.concurrent.Callable<Object> {
    Object value
    String label
    boolean broken
    int reads
    Object call() {
        reads++
        if (broken) throw new IllegalStateException('broken file graph leaf')
        value
    }
    String toString() { label }
}
class VlieProbeTask {
    List dependencies = []
    int reads
    Object getTaskDependencies() {
        new Expando(getDependencies: { ignored -> reads++; dependencies })
    }
}
gradle.projectsEvaluated {
    // Only the leaves are readable whole. Vlie has to walk the graph.
    def proj = new Expando(path: ':graph', files: { entry ->
        if (entry instanceof File) return [files: [entry]]
        throw new IllegalStateException('read this file graph by parts')
    })
    def read = { entry ->
        def out = [] as LinkedHashSet
        def status = vlieResolvableFiles(proj, 'main', entry, out)
        [readable: status.readable, complete: status.complete, files: out.toList()]
    }
    assert vlieOptionalType('org.gradle.api.internal.file.VlieAbsentType').isEmpty()
    assert vlieOptionalType('org.gradle.api.file.FileCollection').type != null
    assert read([]) == [readable: true, complete: true, files: []]
    assert read(null) == [readable: true, complete: true, files: []]
    def first = new File('first.jar')
    def last = new File('last.jar')
    def deep = first
    for (int i = 0; i < 4096; i++) {
        deep = new VlieProbeFile(value: deep, label: 'depth-' + i)
    }
    assert read(deep) == [readable: true, complete: true, files: [first]]
    // A real configurable collection owns the resolver even when a
    // deferred source expands to a deeply nested iterable.
    def nested = 'nested.jar'
    for (int i = 0; i < 4096; i++) {
        nested = [nested]
    }
    def collection = gradle.rootProject.files(
        ({ nested } as java.util.concurrent.Callable))
    assert read(collection) == [readable: true, complete: true,
        files: [gradle.rootProject.file('nested.jar')]]
    def shared = new VlieProbeFile(value: [first, last], label: 'shared')
    def leaves = (0..<2048).collect { new File('wide-' + it + '.jar') }
    assert read(leaves.collect { [shared, it] }) ==
        [readable: true, complete: true, files: [first, last] + leaves]
    assert shared.reads == 1
    assert vlieResolutionFailureReport().isEmpty()

    def cycle = new VlieProbeFile(label: 'cycle')
    cycle.value = [cycle, first]
    def broken = new VlieProbeFile(label: 'broken', broken: true)
    def graph = [cycle, broken, last]
    assert read(graph) == [readable: false, complete: false, files: [first, last]]
    def report = vlieResolutionFailureReport()
    assert report.size() == 1
    assert report[0].contains('module :graph:')
    assert report[0].contains('main')
    assert report[0].toLowerCase().contains('cycl')
    assert report[0].contains('broken file graph leaf')
    assert read(graph) == [readable: false, complete: false, files: [first, last]]
    assert vlieResolutionFailureReport() == report

    // The configuration is enumerable even though one artifact is missing.
    // Java must keep the ordered resolved files and record the missing one.
    def root = gradle.rootProject
    def present = root.file('present.jar')
    present.text = ''
    def partial = root.configurations.detachedConfiguration(
        root.dependencies.create(root.files(present)),
        root.dependencies.create('no.such:module:1.0'))
    // Resolve in a task action, under Gradle's project lock, as model extraction does.
    root.tasks.named('help').configure {
        doLast {
            assert read(partial) == [readable: true, complete: false, files: [present]]
            assert vlieResolutionFailureReport()[0].contains('no.such:module:1.0')
        }
    }

    def leaf = new VlieProbeTask()
    assert vlieCompilesNothing(leaf)
    def chain = leaf
    for (int i = 0; i < 4096; i++) {
        chain = new VlieProbeTask(dependencies: [chain])
    }
    assert vlieCompilesNothing(chain)
    assert leaf.reads == 2
    def sharedTask = new VlieProbeTask()
    def wide = new VlieProbeTask(dependencies: (0..<2048).collect {
        new VlieProbeTask(dependencies: [sharedTask])
    })
    assert vlieCompilesNothing(wide)
    assert sharedTask.reads == 1
    def taskCycle = new VlieProbeTask()
    taskCycle.dependencies = [taskCycle]
    assert vlieCompilesNothing(taskCycle)
    taskCycle.dependencies << gradle.rootProject.tasks.create('probeCompile', JavaCompile)
    assert !vlieCompilesNothing(taskCycle)
    def kotlinCycle = new VlieProbeTask(dependencies: [
        gradle.rootProject.tasks.create('compileProbeKotlin')
    ])
    assert !vlieCompilesNothing(kotlinCycle)
    def nativeCpp = new VlieProbeTask(dependencies: [
        gradle.rootProject.tasks.create('compileJava_pluginExecutableJava_pluginCpp')
    ])
    assert vlieCompilesNothing(nativeCpp)
}
"#,
    );
    std::fs::write(script.path(), source).unwrap();
    let mut command = Command::new(gradle.unwrap());
    vlie_sync_core::configure_test_gradle_command(&mut command, &root);
    let output = command
        .current_dir(root)
        .args(["--offline", "--init-script"])
        .arg(script.path())
        .arg("help")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

/// A collection created by another project resolves raw and deferred paths
/// in that project. Reusing the same entries in distinct collections must
/// not conflate their resolver scopes. A failed lazy entry still leaves
/// its readable siblings available as dependencies of the consumer.
#[test]
fn cross_project_file_collections_keep_their_own_resolvers() {
    let healthy = r#"
plugins { id 'java' }
def relative = 'libs/shared.jar'
def lazy = { ['libs/lazy.jar'] } as java.util.concurrent.Callable
def provider = providers.provider { 'libs/provider.jar' }
compileJava.classpath = files(
    project(':left').files(relative, lazy, provider),
    project(':right').files(relative, lazy, provider))
"#;
    let broken = r#"
plugins { id 'java' }
def broken = {
    throw new GradleException('foreign lazy file read failed')
} as java.util.concurrent.Callable
def foreign = project(':left').files(
    'libs/before.jar', broken,
    ({ 'libs/after.jar' } as java.util.concurrent.Callable))
compileJava.classpath = files(foreign)
"#;
    let main = ("src/main/java/p/A.java", SOURCE);
    let Some((_tmp, root, config)) = sync_modules(&[
        module(
            "left",
            "plugins { id 'base' }",
            &[
                ("libs/shared.jar", ""),
                ("libs/lazy.jar", ""),
                ("libs/provider.jar", ""),
                ("libs/before.jar", ""),
                ("libs/after.jar", ""),
            ],
        ),
        module(
            "right",
            "plugins { id 'base' }",
            &[
                ("libs/shared.jar", ""),
                ("libs/lazy.jar", ""),
                ("libs/provider.jar", ""),
            ],
        ),
        module("healthy", healthy, &[main]),
        module("broken", broken, &[main]),
    ]) else {
        return;
    };

    let report = report(&config, ".");
    assert_eq!(report.lines().count(), 1, "{report}");
    let failed = line(report, ":broken");
    assert!(failed.contains("foreign lazy file read failed"), "{failed}");
    assert!(!failed.contains("missing file"), "{failed}");

    let healthy = config.modules.iter().find(|m| m.id == ":healthy").unwrap();
    let main = healthy
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .unwrap();
    assert!(!main.classpath_incomplete, "{main:?}");
    let paths: Vec<&Path> = main
        .classpath
        .iter()
        .map(|item| match item {
            ClasspathItem::Archive { index } => Path::new(&config.jar_pool[*index].path),
            ClasspathItem::Compilation { .. } => panic!("unexpected compilation: {item:?}"),
        })
        .collect();
    let expected: Vec<PathBuf> = ["left", "right"]
        .into_iter()
        .flat_map(|owner| {
            ["shared.jar", "lazy.jar", "provider.jar"]
                .into_iter()
                .map(move |jar| Path::new(owner).join("libs").join(jar))
        })
        .map(|relative| root.join(relative))
        .collect();
    assert_eq!(
        paths,
        expected.iter().map(PathBuf::as_path).collect::<Vec<_>>()
    );

    let broken = config.modules.iter().find(|m| m.id == ":broken").unwrap();
    let main = broken
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .unwrap();
    assert!(main.classpath_incomplete, "{main:?}");
    assert!(main.classpath.is_empty(), "{main:?}");
    let recovered: Vec<&Path> = broken
        .dependency_refs
        .iter()
        .filter(|r| r.scope == "compile")
        .map(|r| Path::new(&config.jar_pool[r.index].path))
        .collect();
    assert_eq!(
        recovered,
        [
            root.join("left/libs/before.jar").as_path(),
            root.join("left/libs/after.jar").as_path(),
        ]
    );
}

/// A single normalized archive declaration can name multiple source sets,
/// whose edges follow the source-set order. Projects sharing a build
/// directory can also share an absent file: a compiling owner suffices,
/// or the first project path names the loss when no owner compiles.
#[test]
fn shared_output_owners_preserve_source_set_and_build_directory_order() {
    let producer = r#"
plugins { id 'java-library' }
sourceSets { blue; green }
def archive = file("$buildDir/shared.jar")
def alternate = new File("$buildDir/../build/shared.jar")
tasks.register('blueJar') {
    ext.archiveFile = new Expando(get: { new Expando(asFile: alternate) })
}
tasks.register('greenJar') {
    ext.archiveFile = new Expando(get: { new Expando(asFile: archive) })
}
configurations {
    sharedElements { canBeConsumed = true; canBeResolved = false }
}
artifacts { sharedElements archive }
"#;
    let consumer = r#"
plugins { id 'java' }
dependencies { implementation project(path: ':producer', configuration: 'sharedElements') }
"#;
    let main = ("src/main/java/p/A.java", SOURCE);
    let Some((_tmp, root, config)) = sync_modules(&[
        module(
            "producer",
            producer,
            &[
                main,
                ("src/blue/java/p/B.java", "package p; class B {}"),
                ("src/green/java/p/C.java", "package p; class C {}"),
            ],
        ),
        module("consumer", consumer, &[main]),
        module(
            "a-empty",
            r#"plugins { id 'base' }
layout.buildDirectory.set(file("$rootDir/shared-complete"))"#,
            &[],
        ),
        module(
            "z-compiling",
            r#"plugins { id 'java' }
layout.buildDirectory.set(file("$rootDir/shared-complete"))"#,
            &[main],
        ),
        module(
            "a-absent",
            r#"plugins { id 'base' }
layout.buildDirectory.set(file("$rootDir/shared-absent"))"#,
            &[],
        ),
        module(
            "z-absent",
            r#"plugins { id 'base' }
layout.buildDirectory.set(file("$rootDir/shared-absent"))"#,
            &[],
        ),
        module(
            "complete",
            r#"plugins { id 'java' }
dependencies { implementation files("$rootDir/shared-complete/unowned.jar") }"#,
            &[main],
        ),
        module(
            "missing",
            r#"plugins { id 'java' }
dependencies { implementation files("$rootDir/shared-absent/unowned.jar") }"#,
            &[main],
        ),
    ]) else {
        return;
    };
    let report = report(&config, ".");
    assert_eq!(report.lines().count(), 1, "{report}");
    let missing = line(report, ":missing");
    assert!(
        missing.contains(&format!(
            "unbuilt output of source-less project :a-absent: {}",
            root.join("shared-absent/unowned.jar").display()
        )),
        "{missing}"
    );
    for id in [":complete", ":missing"] {
        let module = config.modules.iter().find(|m| m.id == id).unwrap();
        let main = module
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .unwrap();
        assert_eq!(main.classpath_incomplete, id == ":missing", "{id}");
    }
    let consumer = config.modules.iter().find(|m| m.id == ":consumer").unwrap();
    let owners: Vec<&str> = consumer
        .module_deps
        .iter()
        .filter(|dep| dep.id == ":producer" && dep.scope == "compile")
        .filter_map(|dep| dep.compilation.as_deref())
        .collect();
    assert_eq!(owners, ["blue", "green"]);
    let main = consumer
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .unwrap();
    assert!(!main.classpath_incomplete, "{main:?}");
    assert!(
        matches!(
            main.classpath.as_slice(),
            [ClasspathItem::Compilation { module, compilation }]
                if module == ":producer" && compilation == "green"
        ),
        "{:?}",
        main.classpath
    );
}

/// Multiple consumers select each producer's non-main variant and read
/// the same outputs in a different order than their owning source sets.
/// Each declared archive is read exactly once, even with repeated edges
/// and both file and directory outputs on the classpath.
#[test]
fn gradle_output_index_preserves_order_in_a_generated_build() {
    let producers: Vec<String> = (0..16).map(|i| format!("producer{i:02}")).collect();
    let consumers: Vec<String> = (0..6).map(|i| format!("consumer{i:02}")).collect();
    let producer_build = r#"
plugins { id 'java-library' }
sourceSets { blue; green }
// Count reads of the archive paths without measuring Gradle's own task
// or provider work. Each source-set archive is a declared file output.
def reads = [blue: 0, green: 0]
['blue', 'green'].each { name ->
    def output = file("$buildDir/${name}.jar")
    tasks.register(name + 'Jar') {
        ext.archiveFile = new Expando(get: {
            reads[name]++
            new Expando(asFile: output)
        })
    }
}
configurations {
    blueElements { canBeConsumed = true; canBeResolved = false }
}
artifacts { blueElements file("$buildDir/blue.jar") }
gradle.projectsEvaluated {
    rootProject.tasks.named('vlieProjectModel').configure {
        doLast { assert reads == [blue: 1, green: 1] }
    }
}
"#;
    let mut modules = Vec::new();
    for name in &producers {
        modules.push(module(
            name,
            producer_build,
            &[
                ("src/main/java/p/A.java", SOURCE),
                ("src/blue/java/p/A.java", SOURCE),
                ("src/green/java/p/A.java", SOURCE),
            ],
        ));
    }
    let dependencies = producers
        .iter()
        .map(|name| {
            format!("implementation project(path: ':{name}', configuration: 'blueElements')\n")
        })
        .collect::<String>();
    let outputs = producers
        .iter()
        .rev()
        .map(|name| {
            format!(
                "\"$rootDir/{name}/build/classes/java/green\", \
                 \"$rootDir/{name}/build/blue.jar\", \
                 \"$rootDir/{name}/build/classes/java/blue\", \
                 \"$rootDir/{name}/build/classes/java/main\","
            )
        })
        .collect::<String>();
    let consumer_build = format!(
        "plugins {{ id 'java' }}\n\
         sourceSets {{ early; late }}\n\
         dependencies {{ {dependencies} }}\n\
         compileJava.classpath = files('libs/before.jar', {outputs}\n\
           'libs/after.jar', \"$buildDir/classes/java/late\", \"$buildDir/classes/java/early\")\n"
    );
    for name in &consumers {
        modules.push(module(
            name,
            &consumer_build,
            &[
                ("src/main/java/p/A.java", SOURCE),
                ("src/early/java/p/A.java", SOURCE),
                ("src/late/java/p/A.java", SOURCE),
                ("libs/before.jar", ""),
                ("libs/after.jar", ""),
            ],
        ));
    }
    let Some((_tmp, _root, config)) = sync_modules(&modules) else {
        return;
    };
    assert!(config.is_complete(), "{:?}", config.failed_builds);
    for name in &consumers {
        let module = config
            .modules
            .iter()
            .find(|m| m.id == format!(":{name}"))
            .unwrap();
        let main = module
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .unwrap();
        let actual: Vec<String> = main
            .classpath
            .iter()
            .map(|item| match item {
                ClasspathItem::Archive { index } => Path::new(&config.jar_pool[*index].path)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                ClasspathItem::Compilation {
                    module,
                    compilation,
                } => format!("{module}/{compilation}"),
            })
            .collect();
        let mut expected = vec!["before.jar".to_string()];
        for producer in producers.iter().rev() {
            for set in ["green", "blue", "main"] {
                expected.push(format!(":{producer}/{set}"));
            }
        }
        expected.extend([
            "after.jar".to_string(),
            format!(":{name}/late"),
            format!(":{name}/early"),
        ]);
        assert_eq!(actual, expected, "{name}");
        assert_eq!(main.depends_on, ["early", "late"], "{name}");
        for producer in &producers {
            assert!(
                module.module_deps.iter().any(|dep| {
                    dep.id == format!(":{producer}") && dep.compilation.as_deref() == Some("blue")
                }),
                "{name} lost {producer}/blue: {:?}",
                module.module_deps
            );
        }
        assert!(!main.classpath_incomplete, "{name}");
    }
}
