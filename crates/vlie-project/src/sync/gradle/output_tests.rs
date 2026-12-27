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
           options.compilerArgs += ['-d', 'forked-out']\n\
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
