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
             extensions.add('kotlin', new Expando(kotlinPluginVersion: '1.9.25',\n\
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
    let output = gradle
        .current_dir(&root)
        .args([
            "--no-daemon",
            "--offline",
            "--max-workers=1",
            "-Dorg.gradle.jvmargs=-Xmx512m -XX:TieredStopAtLevel=1",
            "--init-script",
        ])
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
