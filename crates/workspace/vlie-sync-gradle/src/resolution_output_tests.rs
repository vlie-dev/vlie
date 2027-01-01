// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Raw Gradle init-script model and graph probes.

use super::*;
use vlie_fixtures::testing::lacks;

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
    configure_test_gradle_command(&mut gradle, &root);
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
    configure_test_gradle_command(&mut command, &root);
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
