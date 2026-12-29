// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class output directory (`java_output` / `-d`) extraction in Gradle sync,
//! covering standard Java source sets, forked tasks with and without `-d`,
//! javac option-operand boundaries, verbatim spaces in paths, and both Android
//! variant and fallback extraction branches.

use std::path::Path;

use vlie_common::testing::lacks;

use super::*;

#[test]
fn gradle_sync_records_java_and_forked_class_output_dirs() {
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
         sourceSets {\n\
           forkedNoD {}\n\
           forkedWithD {}\n\
           forkedEmptyD {}\n\
           operandBoundary {}\n\
           spacedDir {}\n\
         }\n\
         tasks.named('compileTestJava') {\n\
           destinationDirectory.set(layout.buildDirectory.dir('custom-test-classes'))\n\
         }\n\
         tasks.named('compileForkedNoDJava') {\n\
           options.fork = true\n\
           options.forkOptions.executable = '/opt/jdk/bin/javac'\n\
           destinationDirectory.convention((org.gradle.api.file.Directory) null)\n\
           destinationDirectory.set((org.gradle.api.file.Directory) null)\n\
         }\n\
         tasks.named('compileForkedWithDJava') {\n\
           options.fork = true\n\
           options.forkOptions.executable = '/opt/jdk/bin/javac'\n\
           destinationDirectory.convention((org.gradle.api.file.Directory) null)\n\
           destinationDirectory.set((org.gradle.api.file.Directory) null)\n\
           options.compilerArgs += ['-d', 'earlier-out', '-d', 'forked-out']\n\
         }\n\
         tasks.named('compileForkedEmptyDJava') {\n\
           options.fork = true\n\
           options.forkOptions.executable = '/opt/jdk/bin/javac'\n\
           destinationDirectory.convention((org.gradle.api.file.Directory) null)\n\
           destinationDirectory.set((org.gradle.api.file.Directory) null)\n\
           options.compilerArgs += ['-d', '']\n\
         }\n\
         tasks.named('compileOperandBoundaryJava') {\n\
           options.fork = true\n\
           options.forkOptions.executable = '/opt/jdk/bin/javac'\n\
           destinationDirectory.convention((org.gradle.api.file.Directory) null)\n\
           destinationDirectory.set((org.gradle.api.file.Directory) null)\n\
           options.compilerArgs += ['-encoding', '-d', 'not-a-dir']\n\
         }\n\
         tasks.named('compileSpacedDirJava') {\n\
           options.fork = true\n\
           options.forkOptions.executable = '/opt/jdk/bin/javac'\n\
           destinationDirectory.convention((org.gradle.api.file.Directory) null)\n\
           destinationDirectory.set((org.gradle.api.file.Directory) null)\n\
           options.compilerArgs += ['-d', ' out dir ']\n\
         }\n",
    );
    write("src/main/java/p/A.java", "package p; class A {}\n");
    write("src/test/java/p/ATest.java", "package p; class ATest {}\n");
    write("src/forkedNoD/java/p/N.java", "package p; class N {}\n");
    write("src/forkedWithD/java/p/W.java", "package p; class W {}\n");
    write("src/forkedEmptyD/java/p/E.java", "package p; class E {}\n");
    write(
        "src/operandBoundary/java/p/B.java",
        "package p; class B {}\n",
    );
    write("src/spacedDir/java/p/S.java", "package p; class S {}\n");

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();
    let comp = |name: &str| {
        config.modules[0]
            .compilations
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("missing compilation {name}"))
    };

    assert_eq!(
        comp("main").java_output.as_deref().map(Path::new),
        Some(root.join("build/classes/java/main").as_path())
    );
    assert_eq!(
        comp("test").java_output.as_deref().map(Path::new),
        Some(root.join("build/custom-test-classes").as_path())
    );
    assert!(comp("forkedNoD").java_compiler_command_line);
    assert_eq!(comp("forkedNoD").java_output, None);
    assert!(comp("forkedWithD").java_compiler_command_line);
    assert_eq!(
        comp("forkedWithD").java_output.as_deref().map(Path::new),
        Some(root.join("forked-out").as_path())
    );
    assert_eq!(
        comp("forkedEmptyD").java_output.as_deref().map(Path::new),
        Some(root.as_path())
    );
    assert_eq!(comp("operandBoundary").java_output, None);
    assert_eq!(
        comp("spacedDir").java_output.as_deref().map(Path::new),
        Some(root.join(" out dir ").as_path())
    );
}

#[test]
fn gradle_sync_records_android_variant_and_fallback_class_output_dirs() {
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
        "rootProject.name = 'p'\n\
         include 'android-variant'\n\
         include 'android-fallback'\n",
    );

    write(
        "android-variant/build.gradle",
        "def set = { n -> new Expando(name: n, java: new Expando(srcDirs: [file(\"src/$n/java\")])) }\n\
         def dirProp = { File f -> new Expando(asFile: new Expando(getOrNull: { f })) }\n\
         def makeTask = { File dir, List args ->\n\
           new Expando(classpath: files(), destinationDirectory: dirProp(dir),\n\
             options: new Expando(compilerArgs: args, allCompilerArgs: args, fork: false))\n\
         }\n\
         def prov = { t -> new Expando(get: { t }) }\n\
         def mainTask = makeTask(file('build/android-main'), [])\n\
         def unitTestTask = makeTask(file('build/android-unit-ignored'), ['-d', 'build/android-unit-d'])\n\
         def androidTestTask = makeTask(null, [])\n\
         def variant = new Expando(name: 'debug',\n\
           javaCompileProvider: prov(mainTask),\n\
           unitTestVariant: new Expando(javaCompileProvider: prov(unitTestTask)),\n\
           testVariant: new Expando(javaCompileProvider: prov(androidTestTask)))\n\
         class AndroidVariantExt { List sourceSets; List applicationVariants; List bootClasspath = [] }\n\
         extensions.add('android', new AndroidVariantExt(\n\
           sourceSets: [set('main'), set('test'), set('androidTest')],\n\
           applicationVariants: [variant]))\n",
    );
    write(
        "android-variant/src/main/java/p/M.java",
        "package p; class M {}\n",
    );
    write(
        "android-variant/src/test/java/p/T.java",
        "package p; class T {}\n",
    );
    write(
        "android-variant/src/androidTest/java/p/AT.java",
        "package p; class AT {}\n",
    );

    write(
        "android-fallback/build.gradle",
        "def set = { n -> new Expando(name: n, java: new Expando(srcDirs: [file(\"src/$n/java\")])) }\n\
         def dirProp = { File f -> new Expando(asFile: new Expando(getOrNull: { f })) }\n\
         extensions.add('android', new Expando(\n\
           sourceSets: [set('main'), set('test')], bootClasspath: []))\n\
         tasks.register('compileDebugJavaWithJavac') {\n\
           ext.classpath = files()\n\
           ext.destinationDirectory = dirProp(file('build/fallback-main'))\n\
           ext.options = new Expando(compilerArgs: [], allCompilerArgs: [], fork: false)\n\
         }\n\
         tasks.register('compileDebugUnitTestJavaWithJavac') {\n\
           ext.classpath = files()\n\
           ext.destinationDirectory = dirProp(file('build/fallback-test-ignored'))\n\
           ext.options = new Expando(compilerArgs: ['-d', 'build/fallback-test-d'],\n\
             allCompilerArgs: ['-d', 'build/fallback-test-d'], fork: false)\n\
         }\n",
    );
    write(
        "android-fallback/src/main/java/p/FM.java",
        "package p; class FM {}\n",
    );
    write(
        "android-fallback/src/test/java/p/FT.java",
        "package p; class FT {}\n",
    );

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();
    let comp = |module_id: &str, name: &str| {
        let module = config
            .modules
            .iter()
            .find(|m| m.id == module_id)
            .unwrap_or_else(|| panic!("missing module {module_id}"));
        module
            .compilations
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| {
                panic!(
                    "missing compilation {name} in {module_id} (got {:?})",
                    module
                        .compilations
                        .iter()
                        .map(|c| &c.name)
                        .collect::<Vec<_>>()
                )
            })
    };

    let av_root = root.join("android-variant");
    assert_eq!(
        comp(":android-variant", "main")
            .java_output
            .as_deref()
            .map(Path::new),
        Some(av_root.join("build/android-main").as_path())
    );
    assert_eq!(
        comp(":android-variant", "test")
            .java_output
            .as_deref()
            .map(Path::new),
        Some(av_root.join("build/android-unit-d").as_path())
    );
    assert_eq!(comp(":android-variant", "androidTest").java_output, None);

    let af_root = root.join("android-fallback");
    assert_eq!(
        comp(":android-fallback", "main")
            .java_output
            .as_deref()
            .map(Path::new),
        Some(af_root.join("build/fallback-main").as_path())
    );
    assert_eq!(
        comp(":android-fallback", "test")
            .java_output
            .as_deref()
            .map(Path::new),
        Some(af_root.join("build/fallback-test-d").as_path())
    );
}

/// A Scala-only producer has no Java or Kotlin source roots, but its class
/// directory must still reach a Kotlin compilation that reads it (#3040).
#[test]
fn scala_only_output_reaches_kotlin_compilation() {
    let Ok(gradle) = which::which("gradle") else {
        lacks("gradle on PATH", false);
        return;
    };
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "settings.gradle",
        "rootProject.name = 'scala-output'\n\
         include 'scala', 'kotlin', 'groovy', 'java', 'failed-scala'\n",
    );
    // The sync test needs the declared output directory, so no Scala compiler
    // download is needed. The Scala/Kotlin sources are the compiler-verified
    // reduction recorded in #3040.
    write(
        "scala/build.gradle",
        "plugins { id 'scala'; id 'java-library' }\n\
         tasks.named('compileScala') { enabled = false }\n\
         dependencies { api files('libs/api.jar') }\n",
    );
    write(
        "scala/src/main/scala/probe/partner/Helper.scala",
        "package probe.partner\ncase class DemoCaseClass(number: Int)\n\
         object Helper { def value(): Int = 7 }\n",
    );
    write("scala/libs/api.jar", "");
    // The failed source set has a declared output but no class directory.
    write("failed-scala/build.gradle", "plugins { id 'scala' }\n");
    write(
        "failed-scala/src/main/scala/Unbuilt.scala",
        "class Unbuilt {}\n",
    );
    let failed_output = root.join("failed-scala/build/classes/scala/main");
    let scala_output = root.join("scala/build/classes/scala/main");
    std::fs::create_dir_all(&scala_output).unwrap();
    // The model reads directory contents, not the classfile format.
    std::fs::write(scala_output.join("Helper.class"), b"class output").unwrap();
    // Model the Kotlin plugin's source set and compiler libraries without
    // downloading the plugin, as the KMP model tests do.
    write(
        "kotlin/build.gradle",
        r#"
        configurations.create('jvmApiElements') {
            canBeConsumed = true
            canBeResolved = false
            attributes.attribute(Usage.USAGE_ATTRIBUTE, objects.named(Usage, Usage.JAVA_API))
            attributes.attribute(Category.CATEGORY_ATTRIBUTE, objects.named(Category, Category.LIBRARY))
        }
        extensions.add('kotlin', new Expando(targets: [], sourceSets: [
            new Expando(name: 'main', dependsOn: [],
                kotlin: new Expando(srcDirs: [file('src/main/kotlin')]))
        ]))
        tasks.register('compileKotlin') {
            ext.libraries = files(project(':scala').layout.buildDirectory.dir('classes/scala/main'))
        }
        "#,
    );
    write(
        "kotlin/src/main/kotlin/probe/reader/Use.kt",
        "package probe.reader\nimport probe.partner.DemoCaseClass\n\
         import probe.partner.Helper\nfun use() = DemoCaseClass(Helper.value())\n",
    );

    // A companion compiler's main and test outputs are separate
    // compilations even without Java or Kotlin source roots.
    write("groovy/build.gradle", "plugins { id 'groovy' }\n");
    write("groovy/src/main/groovy/Helper.groovy", "class Helper {}\n");
    write(
        "groovy/src/test/groovy/TestOnly.groovy",
        "class TestOnly {}\n",
    );
    let groovy_main = root.join("groovy/build/classes/groovy/main");
    let groovy_test = root.join("groovy/build/classes/groovy/test");
    std::fs::create_dir_all(&groovy_main).unwrap();
    std::fs::create_dir_all(&groovy_test).unwrap();
    std::fs::write(groovy_main.join("Helper.class"), b"class output").unwrap();
    write(
        "java/build.gradle",
        r#"
        plugins { id 'java' }
        def groovyTestOutput = project(':groovy').layout.buildDirectory.dir('classes/groovy/test')
        dependencies {
            implementation project(':scala')
            implementation project(':groovy')
            testImplementation files(groovyTestOutput)
            testImplementation project(':failed-scala')
        }
        configurations.compileClasspath.attributes.attribute(
            LibraryElements.LIBRARY_ELEMENTS_ATTRIBUTE,
            objects.named(LibraryElements, LibraryElements.JAR))
        "#,
    );
    write("java/src/main/java/Consumer.java", "class Consumer {}\n");
    write(
        "java/src/test/java/ConsumerTest.java",
        "class ConsumerTest {}\n",
    );

    let script = bundled_gradle_init_script().unwrap();
    let output = Command::new(gradle)
        .current_dir(&root)
        .args(script.model_args(None))
        .args([
            "--offline",
            "--no-daemon",
            "--max-workers=1",
            "-Dorg.gradle.jvmargs=-Xmx512m -XX:TieredStopAtLevel=1",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut model: ProjectConfig =
        serde_json::from_slice(&std::fs::read(root.join(SYNC_OUTPUT)).unwrap()).unwrap();
    assert!(model.failed_builds.is_empty(), "{:?}", model.failed_builds);
    let module = |id: &str| model.modules.iter().find(|m| m.id == id).unwrap();
    let compilation = |id: &str, name: &str| {
        module(id)
            .compilations
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("missing compilation {id}:{name}"))
    };
    let scala = module(":scala");
    assert!(scala.source_roots.is_empty());
    assert_eq!(scala.compilations.len(), 1, "absent Scala test output");
    assert!(
        compilation(":scala", "main")
            .other_outputs
            .iter()
            .any(|o| { o.compiler == "scalac" && Path::new(&o.path) == scala_output })
    );
    assert!(matches!(
        scala.exported_classpath.first(),
        Some(crate::ClasspathItem::Compilation { module, compilation })
            if module == ":scala" && compilation == "main"
    ));
    assert!(scala.exported_classpath.iter().any(|entry| matches!(
        entry,
        crate::ClasspathItem::Archive { index }
            if Path::new(&model.jar_pool[*index].path) == root.join("scala/libs/api.jar")
    )));
    let kotlin = module(":kotlin");
    let main = compilation(":kotlin", "main");
    assert!(main.classpath.iter().any(|entry| matches!(
        entry,
        crate::ClasspathItem::Compilation { module, compilation }
            if module == ":scala" && compilation == "main"
    )));
    assert!(
        kotlin
            .unanalyzed_outputs(&model, main)
            .contains(&scala_output),
        "Kotlin main must read the Scala class directory through its project dependency"
    );
    let groovy = module(":groovy");
    assert!(groovy.source_roots.is_empty());
    let test = compilation(":groovy", "test");
    assert_eq!(test.depends_on, ["main"]);
    assert!(
        test.other_outputs
            .iter()
            .any(|o| { o.compiler == "groovyc" && Path::new(&o.path) == groovy_test })
    );
    let java = module(":java");
    let main_outputs = java.unanalyzed_outputs(&model, compilation(":java", "main"));
    assert!(main_outputs.contains(&scala_output));
    assert!(main_outputs.contains(&groovy_main));
    assert!(!main_outputs.contains(&groovy_test));
    let test_outputs = java.unanalyzed_outputs(&model, compilation(":java", "test"));
    assert!(test_outputs.contains(&groovy_main));
    assert!(test_outputs.contains(&groovy_test));
    assert!(!failed_output.exists());
    let failed = compilation(":failed-scala", "main");
    assert!(failed.source_roots.is_empty());
    assert!(
        failed
            .other_outputs
            .iter()
            .any(|o| { o.compiler == "scalac" && Path::new(&o.path) == failed_output })
    );
    let classpath = crate::resolve_classpath(&model);
    for directory in [&scala_output, &groovy_main, &groovy_test] {
        assert!(classpath.jars.iter().any(|jar| &jar.path == directory));
    }
    // Apply the same attributed outcome that the generation driver records
    // when compileScala fails before it writes its destination directory.
    let mut outcome = GenerationOutcome::default();
    outcome.record_compilation(":failed-scala".into(), "main".into());
    outcome.record_reason("source generator task :failed-scala:compileScala failed".into());
    apply_generation_outcome(&mut model, &outcome);
    assert!(!model.is_complete());
    let incomplete = model.incomplete_compilations();
    assert!(incomplete.contains(&(":failed-scala".into(), "main".into())));
    assert!(incomplete.contains(&(":java".into(), "test".into())));
    assert!(!incomplete.contains(&(":java".into(), "main".into())));
    assert!(!incomplete.contains(&(":kotlin".into(), "main".into())));
}

/// REQ-8702: a module with no source or bytecode still resolves project
/// variant edges. The local Maven repository observes metadata requests
/// but must receive no requests for either binary or source archives.
#[test]
fn source_less_gradle_module_reads_variant_metadata_without_artifacts() {
    let Ok(gradle) = which::which("gradle") else {
        lacks("gradle on PATH", false);
        return;
    };
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "settings.gradle",
        "rootProject.name = 'metadata-edges'\ninclude 'producer', 'transitive', 'aggregator'\n",
    );
    write(
        "producer/build.gradle",
        "plugins { id 'java-library'; id 'java-test-fixtures' }\n\
         dependencies { testFixturesApi(testFixtures(project(':transitive'))) }\n",
    );
    write(
        "transitive/build.gradle",
        "plugins { id 'java-library'; id 'java-test-fixtures' }\n",
    );
    write("transitive/src/main/java/T.java", "class T {}\n");
    write("transitive/src/testFixtures/java/TF.java", "class TF {}\n");
    write("producer/src/main/java/A.java", "class A {}\n");
    write("producer/src/testFixtures/java/F.java", "class F {}\n");
    write(
        "aggregator/build.gradle",
        r#"
import com.sun.net.httpserver.HttpServer

plugins { id 'java' }

def requests = Collections.synchronizedList([])
def server = HttpServer.create(new InetSocketAddress('127.0.0.1', 0), 0)
server.createContext('/') { exchange ->
    try {
        def path = exchange.requestURI.path
        requests << path
        if (path.endsWith('/external-1.pom')) {
            def pom = ('<project><modelVersion>4.0.0</modelVersion>' +
                '<groupId>fixture</groupId><artifactId>external</artifactId>' +
                '<version>1</version></project>').getBytes('UTF-8')
            exchange.responseHeaders.set('Content-Type', 'application/xml')
            if (exchange.requestMethod == 'HEAD') {
                exchange.responseHeaders.set('Content-Length', pom.length.toString())
                exchange.sendResponseHeaders(200, -1)
            } else {
                exchange.sendResponseHeaders(200, pom.length)
                exchange.responseBody.write(pom)
            }
        } else if (path.endsWith('.jar')) {
            // Supply any archive the old model reader tries to resolve.
            exchange.sendResponseHeaders(200, -1)
        } else {
            exchange.sendResponseHeaders(404, -1)
        }
    } finally {
        exchange.close()
    }
}
server.start()
gradle.buildFinished { server.stop(0) }
repositories {
    maven {
        // The build's unique directory name avoids reusing prior metadata.
        url = uri("http://127.0.0.1:${server.address.port}/${rootProject.projectDir.name}/")
        allowInsecureProtocol = true
    }
}
dependencies {
    implementation 'fixture:external:1'
    implementation(testFixtures(project(':producer')))
}
rootProject.tasks.named('vlieProjectModel').configure {
    doLast {
        assert requests.any { it.endsWith('/external-1.pom') }
        assert !requests.any { it.contains('.jar') }: requests
    }
}
"#,
    );
    let script = bundled_gradle_init_script().unwrap();
    let output = Command::new(gradle)
        .current_dir(&root)
        .args(script.model_args(None))
        .args([
            "--no-daemon",
            "--max-workers=1",
            "-Dorg.gradle.jvmargs=-Xmx512m -XX:TieredStopAtLevel=1",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let model: ProjectConfig =
        serde_json::from_slice(&std::fs::read(root.join(SYNC_OUTPUT)).unwrap()).unwrap();
    assert!(model.is_complete(), "{:?}", model.failed_builds);
    let aggregator = model
        .modules
        .iter()
        .find(|m| m.id == ":aggregator")
        .unwrap();
    assert!(aggregator.source_roots.is_empty());
    assert!(aggregator.compilations.is_empty());
    assert!(aggregator.dependency_refs.is_empty());
    assert!(aggregator.exported_classpath.is_empty());
    for producer in [":producer", ":transitive"] {
        assert!(
            aggregator.module_deps.iter().any(|dep| {
                dep.id == producer && dep.compilation.as_deref() == Some("testFixtures")
            }),
            "{:?}",
            aggregator.module_deps
        );
    }
}

/// A missing optional Kotlin getter is normal, while an existing getter
/// that throws a missing-property error within its own implementation
/// must report its cause against the compilation that reads it.
#[test]
fn optional_kotlin_api_absence_is_silent_but_getter_failure_is_incomplete() {
    let Ok(gradle) = which::which("gradle") else {
        lacks("gradle on PATH", false);
        return;
    };
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("settings.gradle", "rootProject.name = 'optional-getter'\n");
    write(
        "build.gradle",
        r#"
configurations.create('jvmApiElements') {
    canBeConsumed = true
    canBeResolved = false
    attributes.attribute(Usage.USAGE_ATTRIBUTE, objects.named(Usage, Usage.JAVA_API))
    attributes.attribute(Category.CATEGORY_ATTRIBUTE, objects.named(Category, Category.LIBRARY))
}
class PlainSourceSet {
    String name
    Object kotlin
    List dependsOn = []
}
class BrokenSourceSet extends PlainSourceSet {
    Object getLanguageSettings() {
        throw new MissingPropertyException('inside existing getter', BrokenSourceSet)
    }
}
def main = new PlainSourceSet(name: 'main',
    kotlin: new Expando(srcDirs: [file('src/main/kotlin')]))
def test = new BrokenSourceSet(name: 'test',
    kotlin: new Expando(srcDirs: [file('src/test/kotlin')]))
extensions.add('kotlin', new Expando(kotlinPluginVersion: '2.0.21',
    targets: [], sourceSets: [main, test]))
"#,
    );
    write("src/main/kotlin/A.kt", "class A\n");
    write("src/test/kotlin/B.kt", "class B\n");
    let script = bundled_gradle_init_script().unwrap();
    let output = Command::new(gradle)
        .current_dir(&root)
        .args(script.model_args(None))
        .args([
            "--offline",
            "--no-daemon",
            "--max-workers=1",
            "-Dorg.gradle.jvmargs=-Xmx512m -XX:TieredStopAtLevel=1",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let model: ProjectConfig =
        serde_json::from_slice(&std::fs::read(root.join(SYNC_OUTPUT)).unwrap()).unwrap();
    assert_eq!(model.failed_builds.len(), 1, "{:?}", model.failed_builds);
    let report = &model.failed_builds[0];
    assert!(report.unresolved_only);
    assert!(
        report.error.contains("languageSettings"),
        "{}",
        report.error
    );
    assert!(
        report.error.contains("inside existing getter"),
        "{}",
        report.error
    );
    assert_eq!(report.error.lines().count(), 1, "{}", report.error);
    let module = model.modules.iter().find(|m| m.id == ":").unwrap();
    let comp = |name| module.compilations.iter().find(|c| c.name == name).unwrap();
    assert!(!comp("main").classpath_incomplete, "{:?}", comp("main"));
    assert!(comp("test").classpath_incomplete, "{:?}", comp("test"));
    assert!(!comp("test").source_roots.is_empty());
}
