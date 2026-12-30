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
         include 'android-fallback', 'android-kmp'\n",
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
           applicationVariants: [variant]))\n\
         def kt = { n -> new Expando(name: n, dependsOn: [],\n\
           kotlin: new Expando(srcDirs: [file(\"src/$n/kotlin\")])) }\n\
         extensions.add('kotlin', new Expando(\n\
           sourceSets: [kt('main'), kt('test'), kt('androidTest')]))\n",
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
         def kt = { n -> new Expando(name: n, dependsOn: [],\n\
           kotlin: new Expando(srcDirs: [file(\"src/$n/kotlin\")])) }\n\
         extensions.add('kotlin', new Expando(\n\
           sourceSets: [kt('main'), kt('test'), kt('androidTest')]))\n\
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

    for module in ["android-variant", "android-fallback"] {
        for name in ["main", "test", "androidTest"] {
            write(&format!("{module}/src/{name}/kotlin/K.kt"), "class K");
        }
    }
    write(
        "android-kmp/build.gradle",
        r#"
        def source = { n -> new Expando(name:n, dependsOn:[],
            kotlin:new Expando(srcDirs:[file("src/$n/kotlin")])) }
        def sets = ['androidMain', 'androidHostTest', 'androidDeviceTest'].collect(source)
        def compilation = { ss ->
            def conf = configurations.create(ss.name + 'CompileClasspath')
            new Expando(name:ss.name, defaultSourceSet:ss,
                compileDependencyConfigurationName:conf.name,
                output:new Expando(classesDirs:files()), associatedCompilations:[])
        }
        def comps = sets.collect(compilation)
        comps[1].associatedCompilations = [comps[0]]
        comps[2].associatedCompilations = [comps[0]]
        extensions.add('kotlin', new Expando(kotlinPluginVersion:'2.4.20',
            targets:[new Expando(platformType:'androidJvm', compilations:comps)],
            sourceSets:sets))
    "#,
    );
    for name in ["androidMain", "androidHostTest", "androidDeviceTest"] {
        write(&format!("android-kmp/src/{name}/kotlin/K.kt"), "class K");
    }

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

    for name in ["test", "androidTest"] {
        assert_eq!(
            comp(":android-variant", name).friend_compilations,
            vec!["main"]
        );
    }
    assert!(
        comp(":android-variant", "main")
            .friend_compilations
            .is_empty()
    );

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
    for name in ["test", "androidTest"] {
        let test = comp(":android-fallback", name);
        assert_eq!(test.friend_compilations, vec!["main"]);
        assert!(test.depends_on.contains(&"main".into()));
    }
    assert!(
        comp(":android-fallback", "androidTest")
            .source_roots
            .iter()
            .any(|path| path.ends_with("androidTest/kotlin"))
    );
    for name in ["androidHostTest", "androidDeviceTest"] {
        assert_eq!(
            comp(":android-kmp", name).friend_compilations,
            vec!["androidMain"]
        );
    }
}

/// An Android Gradle library module (`libraryVariants`) whose Kotlin sources
/// live in `src/main/java`, `src/test/java`, and `src/androidTest/java` grants
/// `main` as a friend compilation to both `test` and `androidTest` (#3239).
#[test]
fn gradle_sync_android_library_grants_main_as_friend_to_test_and_android_test() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |path: &str, content: &str| {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    };
    write(
        "settings.gradle",
        "rootProject.name = 'p'\ninclude 'android-lib'\n",
    );
    write(
        "android-lib/build.gradle",
        "def set = { n -> new Expando(name: n, java: new Expando(srcDirs: [file(\"src/$n/java\")])) }\n\
         def dirProp = { File f -> new Expando(asFile: new Expando(getOrNull: { f })) }\n\
         def makeTask = { File dir ->\n\
           new Expando(classpath: files(), destinationDirectory: dirProp(dir),\n\
             options: new Expando(compilerArgs: [], allCompilerArgs: [], fork: false))\n\
         }\n\
         def prov = { t -> new Expando(get: { t }) }\n\
         def variant = new Expando(name: 'debug',\n\
           javaCompileProvider: prov(makeTask(file('build/lib-main'))),\n\
           unitTestVariant: new Expando(javaCompileProvider: prov(makeTask(file('build/lib-unit')))),\n\
           testVariant: new Expando(javaCompileProvider: prov(makeTask(file('build/lib-android')))))\n\
         class AndroidLibraryExt { List sourceSets; List libraryVariants; List bootClasspath = [] }\n\
         extensions.add('android', new AndroidLibraryExt(\n\
           sourceSets: [set('main'), set('test'), set('androidTest')],\n\
           libraryVariants: [variant]))\n\
         def kt = { n -> new Expando(name: n, dependsOn: [],\n\
           kotlin: new Expando(srcDirs: [file(\"src/$n/java\")])) }\n\
         extensions.add('kotlin', new Expando(\n\
           sourceSets: [kt('main'), kt('test'), kt('androidTest')]))\n",
    );
    write(
        "android-lib/src/main/java/example/Db.kt",
        "package example\ninternal object LeaksDbHelper { const val VERSION = 1 }\n\
         internal val String.isOutOfMemory: Boolean get() = isEmpty()\n",
    );
    write(
        "android-lib/src/test/java/example/DbUnitTest.kt",
        "package example\nfun unit() = LeaksDbHelper.VERSION + if (\"\".isOutOfMemory) 1 else 0\n",
    );
    write(
        "android-lib/src/androidTest/java/example/DbTest.kt",
        "package example\nfun instr() = LeaksDbHelper.VERSION + if (\"\".isOutOfMemory) 1 else 0\n",
    );

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let config = sync_gradle(&root, &options).unwrap();
    let module = config
        .modules
        .iter()
        .find(|m| m.id == ":android-lib")
        .unwrap();
    let comp = |name: &str| {
        module
            .compilations
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("missing compilation {name}"))
    };
    assert!(comp("main").friend_compilations.is_empty());
    for name in ["test", "androidTest"] {
        let test = comp(name);
        assert_eq!(test.friend_compilations, vec!["main"]);
        assert!(test.depends_on.contains(&"main".into()));
    }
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

/// A named outgoing test artifact supplies the test compilation even when
/// its archive task has a custom name and destination.
#[test]
fn gradle_custom_test_archive_reaches_consumer_compilation() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |path: &str, content: &str| {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    };
    write(
        "settings.gradle",
        "rootProject.name = 'p'\ninclude 'producer', 'consumer'",
    );
    write(
        "producer/build.gradle",
        r#"
        plugins { id 'java' }
        configurations {
            testArtifacts { canBeConsumed = false; canBeResolved = false }
            inheritedArtifacts {
                canBeConsumed = true; canBeResolved = false
                extendsFrom testArtifacts
            }
            combinedArtifacts { canBeConsumed = true; canBeResolved = false }
        }
        def fixtures = tasks.register('packageFixtures', Jar) {
            archiveFileName = 'fixtures.jar'
            from sourceSets.test.output
        }
        def combined = tasks.register('packageCombined', Jar) {
            archiveFileName = 'combined.jar'
            from sourceSets.main.output
            from sourceSets.test.output
        }
        artifacts {
            testArtifacts fixtures
            combinedArtifacts combined
        }
        // A partially compiled archive still has both sets of writers.
        tasks.named('compileTestJava') { enabled = false }
    "#,
    );
    write(
        "producer/src/main/java/p/Main.java",
        "package p; public class Main {}",
    );
    write(
        "producer/src/test/java/p/Fixture.java",
        "package p; public class Fixture {}",
    );
    // Simulate the output present after only main has compiled and an
    // earlier archive exists. Sync reads the model without compiling test.
    write("producer/build/classes/java/main/p/Main.class", "fixture");
    write("producer/build/libs/combined.jar", "fixture");
    write(
        "consumer/build.gradle",
        r#"
        plugins { id 'java' }
        sourceSets { integrationTest; combinedTest }
        dependencies {
            integrationTestImplementation project(path: ':producer',
                configuration: 'inheritedArtifacts')
            combinedTestImplementation project(path: ':producer',
                configuration: 'combinedArtifacts')
        }
    "#,
    );
    write(
        "consumer/src/integrationTest/java/c/Consumer.java",
        "package c; class Consumer { p.Fixture fixture; }",
    );
    write(
        "consumer/src/combinedTest/java/c/Consumer.java",
        "package c; class Consumer {}",
    );
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let consumer = model
        .modules
        .iter()
        .find(|module| module.id == ":consumer")
        .unwrap();
    let test = consumer
        .compilations
        .iter()
        .find(|comp| comp.name == "integrationTest")
        .unwrap();
    assert!(
        test.classpath.contains(&crate::ClasspathItem::Compilation {
            module: ":producer".into(),
            compilation: "test".into(),
        }),
        "{:?}",
        test.classpath
    );
    assert!(!test.classpath_incomplete);
    assert!(consumer.module_deps.iter().any(|edge| {
        edge.id == ":producer"
            && edge.scope == "integrationTest"
            && edge.compilation.as_deref() == Some("test")
    }));
    assert!(!consumer.module_deps.iter().any(|edge| {
        edge.id == ":producer" && edge.scope == "integrationTest" && edge.compilation.is_none()
    }));
    let combined = consumer
        .compilations
        .iter()
        .find(|comp| comp.name == "combinedTest")
        .unwrap();
    // The binary is already present for the model task. It may not be
    // replaced with the one source compilation whose classes exist on disk.
    assert!(
        root.join("producer/build/classes/java/main/p/Main.class")
            .is_file()
    );
    assert!(
        !root
            .join("producer/build/classes/java/test/p/Fixture.class")
            .exists()
    );
    assert!(
        combined.classpath.iter().any(|entry| match entry {
            crate::ClasspathItem::Archive { index } => {
                model.jar_pool[*index].path.ends_with("combined.jar")
            }
            _ => false,
        }),
        "{:?}",
        combined.classpath
    );
    assert!(
        !consumer
            .module_deps
            .iter()
            .any(|edge| { edge.id == ":producer" && edge.scope == "combinedTest" })
    );
}

/// Custom `testArtifacts` configurations exposing a producer's `test` source
/// set (including extra `src/test/functional` roots and dependencies declared
/// on `testArtifacts`) reach standard-loop Kotlin/Java `integrationTest`
/// consumers, Kotlin-only extension `integrationTest` consumers (such as a
/// module applying `java` alongside a Kotlin extension without the Kotlin JVM
/// plugin), and Java `test` consumers as compilation edges alongside transitive
/// test-artifact dependencies (#3308).
#[test]
fn gradle_custom_test_artifacts_reach_kotlin_and_java_consumers() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |path: &str, content: &str| {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    };
    write(
        "settings.gradle",
        "rootProject.name = 'p'\n\
         include 'test-helper', 'driver-sync', 'driver-kotlin-sync', 'driver-kotlin-ext', 'driver-reactive-streams'\n",
    );
    write("test-helper/build.gradle", "plugins { id 'java' }\n");
    write(
        "test-helper/src/main/java/helper/TestHelper.java",
        "package helper; public class TestHelper {}\n",
    );
    write(
        "driver-sync/build.gradle",
        r#"
        plugins { id 'java' }
        sourceSets {
            test { java.srcDir('src/test/functional') }
        }
        configurations {
            testArtifacts { canBeConsumed = true; canBeResolved = false }
        }
        def testJar = tasks.register('testJar', Jar) {
            archiveClassifier = 'tests'
            from sourceSets.test.output
        }
        dependencies {
            testArtifacts project(':test-helper')
            testArtifacts files('libs/test-dep.jar')
        }
        artifacts {
            testArtifacts testJar
        }
    "#,
    );
    write("driver-sync/libs/test-dep.jar", "placeholder");
    write(
        "driver-sync/src/main/java/com/mongodb/client/Client.java",
        "package com.mongodb.client; public class Client {}",
    );
    write(
        "driver-sync/src/test/functional/com/mongodb/client/Fixture.java",
        "package com.mongodb.client; public class Fixture { public static int id() { return 1; } }",
    );
    // Standard source-set loop path (matching kotlin("jvm"), where
    // integrationTest enters useStandardSourceSets).
    write(
        "driver-kotlin-sync/build.gradle",
        r#"
        plugins { id 'java' }
        sourceSets {
            integrationTest { java.srcDir('src/integrationTest/kotlin') }
        }
        dependencies {
            integrationTestImplementation project(path: ':driver-sync', configuration: 'testArtifacts')
        }
        def kt = { n -> new Expando(name: n, dependsOn: [],
            kotlin: new Expando(srcDirs: [file("src/$n/kotlin")])) }
        extensions.add('kotlin', new Expando(sourceSets: [kt('main'), kt('integrationTest')]))
    "#,
    );
    write(
        "driver-kotlin-sync/src/main/kotlin/Main.kt",
        "package k\nclass Main\n",
    );
    write(
        "driver-kotlin-sync/src/integrationTest/kotlin/SmokeTests.kt",
        "package k\nimport com.mongodb.client.Fixture\nfun smoke() = Fixture.id()\n",
    );
    // Kotlin-only compilation path (module applying `java` alongside a Kotlin
    // extension whose source set does not enter the standard Java loop).
    write(
        "driver-kotlin-ext/build.gradle",
        r#"
        plugins { id 'java' }
        sourceSets { integrationTest }
        dependencies {
            integrationTestImplementation project(path: ':driver-sync', configuration: 'testArtifacts')
        }
        def kt = { n -> new Expando(name: n, dependsOn: [],
            kotlin: new Expando(srcDirs: [file("src/$n/kotlin")])) }
        extensions.add('kotlin', new Expando(sourceSets: [kt('main'), kt('integrationTest')]))
    "#,
    );
    write(
        "driver-kotlin-ext/src/main/kotlin/Main.kt",
        "package k\nclass Main\n",
    );
    write(
        "driver-kotlin-ext/src/integrationTest/kotlin/SmokeTests.kt",
        "package k\nimport com.mongodb.client.Fixture\nfun smoke() = Fixture.id()\n",
    );
    write(
        "driver-reactive-streams/build.gradle",
        r#"
        plugins { id 'java' }
        dependencies {
            testImplementation project(path: ':driver-sync', configuration: 'testArtifacts')
        }
    "#,
    );
    write(
        "driver-reactive-streams/src/test/java/MongoFixture.java",
        "import com.mongodb.client.Fixture;\nclass MongoFixture { int n = Fixture.id(); }\n",
    );

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();

    let producer = model
        .modules
        .iter()
        .find(|m| m.id == ":driver-sync")
        .unwrap();
    let producer_test = producer
        .compilations
        .iter()
        .find(|c| c.name == "test")
        .unwrap();
    assert!(
        producer_test
            .source_roots
            .iter()
            .any(|p| p.ends_with("src/test/functional")),
        "{:?}",
        producer_test.source_roots
    );

    for (module_id, comp_name, scope) in [
        (":driver-kotlin-sync", "integrationTest", "integrationTest"),
        (":driver-kotlin-ext", "integrationTest", "integrationTest"),
        (":driver-reactive-streams", "test", "test"),
    ] {
        let consumer = model.modules.iter().find(|m| m.id == module_id).unwrap();
        let comp = consumer
            .compilations
            .iter()
            .find(|c| c.name == comp_name)
            .unwrap();
        assert!(
            comp.classpath.contains(&crate::ClasspathItem::Compilation {
                module: ":driver-sync".into(),
                compilation: "test".into(),
            }),
            "{module_id}/{comp_name}: {:?}",
            comp.classpath
        );
        assert!(
            comp.classpath.contains(&crate::ClasspathItem::Compilation {
                module: ":test-helper".into(),
                compilation: "main".into(),
            }),
            "missing transitive project dependency of testArtifacts in {module_id}/{comp_name}: {:?}",
            comp.classpath
        );
        assert!(
            comp.classpath.iter().any(|item| match item {
                crate::ClasspathItem::Archive { index } => {
                    model.jar_pool[*index].path.ends_with("test-dep.jar")
                }
                _ => false,
            }),
            "missing transitive file dependency of testArtifacts in {module_id}/{comp_name}: {:?}",
            comp.classpath
        );
        assert!(!comp.classpath_incomplete, "{module_id}/{comp_name}");
        assert!(
            consumer.module_deps.iter().any(|edge| {
                edge.id == ":driver-sync"
                    && edge.scope == scope
                    && edge.compilation.as_deref() == Some("test")
            }),
            "{module_id}: {:?}",
            consumer.module_deps
        );
    }
}

/// Source-less Java+Kotlin modules skip classpath resolution (`REQ-8702`),
/// while multiplatform+`java` modules with Kotlin source roots—including a
/// rootless platform compilation refining a sourced `commonMain`—resolve their
/// Kotlin compilations' classpaths, prepare task-backed library producers, and
/// record `kmp_default_source_set`.
#[test]
fn gradle_sync_skips_sourceless_kotlin_classpath_and_handles_kmp_with_java() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |path: &str, content: &str| {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    };
    write(
        "settings.gradle",
        "rootProject.name = 'p'\ninclude 'sourceless', 'kmp-java', 'kmp-java-refined'\n",
    );
    write(
        "sourceless/build.gradle",
        r#"
        plugins { id 'java' }
        dependencies {
            implementation 'com.example:missing-aggregator-dep:9.9.9'
            testImplementation 'com.example:missing-test-dep:9.9.9'
        }
        def kt = { n -> new Expando(name: n, dependsOn: [],
            kotlin: new Expando(srcDirs: [file("src/$n/kotlin")])) }
        extensions.add('kotlin', new Expando(sourceSets: [kt('main'), kt('test')]))
    "#,
    );
    write(
        "kmp-java/build.gradle",
        r#"
        plugins { id 'java' }
        def generatedLib = file('build/generated-kmp/lib.jar')
        def makeLib = tasks.register('makeKmpLib') {
            outputs.file(generatedLib)
            doLast {
                generatedLib.parentFile.mkdirs()
                generatedLib.text = 'jar'
            }
        }
        def ss = new Expando(name: 'jvmMain', dependsOn: [],
            kotlin: new Expando(srcDirs: [file('src/jvmMain/kotlin')]))
        def conf = configurations.create('jvmMainCompileClasspath')
        def comp = new Expando(
            name: 'main',
            defaultSourceSet: ss,
            compileDependencyConfigurationName: conf.name,
            compileTaskProvider: providers.provider {
                new Expando(libraries: files(makeLib.map { generatedLib }))
            },
            output: new Expando(classesDirs: files()),
            associatedCompilations: [],
        )
        extensions.add('kotlin', new Expando(
            kotlinPluginVersion: '2.4.20',
            targets: [new Expando(platformType: 'jvm', compilations: [comp])],
            sourceSets: [ss],
        ))
    "#,
    );
    write("kmp-java/src/jvmMain/kotlin/K.kt", "package k\nclass K\n");
    // Rootless jvmMain refining sourced commonMain in a Java+KMP module.
    write(
        "kmp-java-refined/build.gradle",
        r#"
        plugins { id 'java' }
        def platformLib = file('build/generated-kmp/platform.jar')
        def makePlatformLib = tasks.register('makePlatformLib') {
            outputs.file(platformLib)
            doLast {
                platformLib.parentFile.mkdirs()
                platformLib.text = 'jar'
            }
        }
        def commonMain = new Expando(name: 'commonMain', dependsOn: [],
            kotlin: new Expando(srcDirs: [file('src/commonMain/kotlin')]))
        def jvmMain = new Expando(name: 'jvmMain', dependsOn: [commonMain],
            kotlin: new Expando(srcDirs: [file('src/jvmMain/kotlin')]))
        def commonConf = configurations.create('commonMainCompileClasspath')
        def jvmConf = configurations.create('jvmMainCompileClasspath')
        dependencies {
            jvmMainCompileClasspath files('libs/platform-dep.jar')
        }
        def jvmComp = new Expando(
            name: 'main',
            defaultSourceSet: jvmMain,
            compileDependencyConfigurationName: jvmConf.name,
            compileTaskProvider: providers.provider {
                new Expando(libraries: files(makePlatformLib.map { platformLib }))
            },
            output: new Expando(classesDirs: files()),
            associatedCompilations: [],
        )
        extensions.add('kotlin', new Expando(
            kotlinPluginVersion: '2.4.20',
            targets: [new Expando(platformType: 'jvm', compilations: [jvmComp])],
            sourceSets: [commonMain, jvmMain],
        ))
    "#,
    );
    write("kmp-java-refined/libs/platform-dep.jar", "placeholder");
    write(
        "kmp-java-refined/src/commonMain/kotlin/Common.kt",
        "package c\nclass Common\n",
    );

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    assert!(
        model.failed_builds.is_empty(),
        "unexpected failed_builds: {:?}",
        model.failed_builds
    );

    let sourceless = model
        .modules
        .iter()
        .find(|m| m.id == ":sourceless")
        .unwrap();
    assert!(sourceless.dependency_refs.is_empty());
    for comp in &sourceless.compilations {
        assert!(
            comp.classpath.is_empty(),
            "{}: {:?}",
            comp.name,
            comp.classpath
        );
        assert!(!comp.classpath_incomplete, "{}", comp.name);
    }

    let kmp_java = model.modules.iter().find(|m| m.id == ":kmp-java").unwrap();
    let jvm_main = kmp_java
        .compilations
        .iter()
        .find(|c| c.name == "jvmMain")
        .unwrap();
    assert!(jvm_main.kmp_default_source_set);
    assert!(
        jvm_main.classpath.iter().any(|item| match item {
            crate::ClasspathItem::Archive { index } => {
                model.jar_pool[*index].path.ends_with("lib.jar")
            }
            _ => false,
        }),
        "expected prepared task-backed library in jvmMain classpath: {:?}",
        jvm_main.classpath
    );

    let kmp_refined = model
        .modules
        .iter()
        .find(|m| m.id == ":kmp-java-refined")
        .unwrap();
    let refined_jvm = kmp_refined
        .compilations
        .iter()
        .find(|c| c.name == "jvmMain")
        .unwrap();
    assert!(refined_jvm.source_roots.is_empty());
    assert!(refined_jvm.kmp_default_source_set);
    assert!(
        refined_jvm.classpath.iter().any(|item| match item {
            crate::ClasspathItem::Archive { index } => {
                model.jar_pool[*index].path.ends_with("platform-dep.jar")
            }
            _ => false,
        }),
        "expected platform-dep.jar in rootless jvmMain classpath: {:?}",
        refined_jvm.classpath
    );
    assert!(
        refined_jvm.classpath.iter().any(|item| match item {
            crate::ClasspathItem::Archive { index } => {
                model.jar_pool[*index].path.ends_with("platform.jar")
            }
            _ => false,
        }),
        "expected prepared platform.jar in rootless jvmMain classpath: {:?}",
        refined_jvm.classpath
    );
}

/// When a Gradle build configures the same generated Kotlin root in both
/// `sourceSets.main.java.srcDirs` and `sourceSets.test.java.srcDirs` (as in
/// `misk-jooq`), sync records the root on both compilations with `test`
/// depending on `main` (#3312).
#[test]
fn gradle_sync_shared_generated_root_keeps_main_and_test_with_dependency() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let write = |path: &str, content: &str| {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    };
    write(
        "settings.gradle",
        "rootProject.name = 'p'\ninclude 'misk-jooq'\n",
    );
    write(
        "misk-jooq/build.gradle",
        r#"
        plugins { id 'java' }
        sourceSets {
            main { java.srcDir('src/test/generated/kotlin') }
            test { java.srcDir('src/test/generated/kotlin') }
        }
    "#,
    );
    write(
        "misk-jooq/src/test/generated/kotlin/misk/jooq/testgen/Movie.kt",
        "package misk.jooq.testgen\nclass Movie\n",
    );
    write(
        "misk-jooq/src/test/java/misk/jooq/JooqTest.kt",
        "package misk.jooq\nimport misk.jooq.testgen.Movie\nclass JooqTest { val m = Movie() }\n",
    );

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let module = model.modules.iter().find(|m| m.id == ":misk-jooq").unwrap();
    let main = module
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .unwrap();
    let test = module
        .compilations
        .iter()
        .find(|c| c.name == "test")
        .unwrap();
    let shared = "misk-jooq/src/test/generated/kotlin";
    assert!(
        main.source_roots.iter().any(|p| p == shared),
        "{:?}",
        main.source_roots
    );
    assert!(
        test.source_roots.iter().any(|p| p == shared),
        "{:?}",
        test.source_roots
    );
    assert!(
        test.depends_on.contains(&"main".into()),
        "{:?}",
        test.depends_on
    );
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
