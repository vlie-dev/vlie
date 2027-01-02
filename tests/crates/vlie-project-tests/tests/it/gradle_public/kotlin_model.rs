// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Gradle kotlin model tests.

use super::sync_gradle;
use std::path::Path;
use vlie_sync_core::SyncOptions;
use vlie_sync_core::config::ClasspathItem;
use vlie_test_support::lacks;

/// Syncs a producer and a consumer that both use the Kotlin plugin's model
/// shape, and returns the classpath of each consumer source set. The
/// producer's `producer_targets` script decides which compilations exist.
///
/// Every producer variant is a consumable configuration carrying its own
/// jar, and each consumer classpath configuration asks for one variant, as
/// Gradle's variant selection does.
fn kmp_consumer_classpaths(
    producer_targets: &str,
    consumer_targets: &str,
    consumer_configurations: &[&str],
) -> Vec<(String, Vec<ClasspathItem>)> {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for module in ["producer", "consumer"] {
        std::fs::create_dir_all(root.join(module).join("src/commonMain/kotlin")).unwrap();
    }
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'kmp'\ninclude ':producer', ':consumer'",
    )
    .unwrap();
    let prelude = r#"
        def source = { n, parents ->
            new Expando(name:n, dependsOn:parents,
                kotlin:new Expando(srcDirs:[file("src/$n/kotlin")]))
        }
        def variant = Attribute.of('vlie.variant', String)
    "#;
    let producer_variants = r#"
        ['metadata', 'jvm', 'android'].each { v ->
            def jar = tasks.register("${v}Jar", Jar) {
                archiveFileName = "producer-${v}.jar"
                destinationDirectory = layout.buildDirectory.dir('libs')
            }
            configurations.create("${v}Elements") {
                canBeConsumed = true
                canBeResolved = false
                attributes.attribute(variant, v)
                outgoing.artifact(jar)
            }
        }
    "#;
    std::fs::write(
        root.join("producer/build.gradle"),
        format!("{prelude}{producer_variants}{producer_targets}"),
    )
    .unwrap();
    let consumer_variants: String = consumer_configurations
        .iter()
        .map(|entry| {
            let (name, wanted) = entry.split_once('=').unwrap();
            format!(
                "configurations.create('{name}') {{
                    canBeResolved = true
                    canBeConsumed = false
                    attributes.attribute(variant, '{wanted}')
                }}
                dependencies.add('{name}', project(':producer'))\n"
            )
        })
        .collect();
    std::fs::write(
        root.join("consumer/build.gradle"),
        format!("{prelude}{consumer_variants}{consumer_targets}"),
    )
    .unwrap();
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let consumer = model.modules.iter().find(|m| m.id == ":consumer").unwrap();
    consumer
        .compilations
        .iter()
        .map(|c| (c.name.clone(), c.classpath.clone()))
        .collect()
}

fn edge(compilation: &str) -> Vec<ClasspathItem> {
    vec![ClasspathItem::Compilation {
        module: ":producer".into(),
        compilation: compilation.into(),
    }]
}

fn classpath_of<'a>(all: &'a [(String, Vec<ClasspathItem>)], name: &str) -> &'a Vec<ClasspathItem> {
    &all.iter().find(|(n, _)| n == name).unwrap().1
}

/// Each consumer source set compiles against the producer variant Gradle
/// selects for it: `commonMain` the metadata jar, owned by the root shared
/// source set rather than by the last one (`webMain`); `jvmMain` the JVM
/// jar; `androidMain` the Android variant, never the metadata jar.
///
/// Runs the real init script, so it needs `gradle` on `PATH`.
#[test]
fn kmp_consumer_edges_follow_the_variant_each_source_set_selects() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let producer = r#"
        def common = source('commonMain', [])
        def web = source('webMain', [common])
        def jvm = source('jvmMain', [common])
        def debug = source('androidDebug', [common])
        def target = { platform, jar, comps ->
            new Expando(platformType:platform, artifactsTaskName:jar, compilations:comps)
        }
        def comp = { set, name, classpath ->
            new Expando(name:name, defaultSourceSet:set,
                compileDependencyConfigurationName:classpath,
                output:new Expando(classesDirs:files()))
        }
        extensions.add('kotlin', new Expando(
            targets:[
                target('common', 'metadataJar',
                    [comp(common, 'main', 'metadata'), comp(web, 'main', 'metadata')]),
                target('jvm', 'jvmJar', [comp(jvm, 'main', 'jvmCompileClasspath')]),
                target('androidJvm', 'androidJar',
                    [comp(debug, 'debug', 'debugCompileClasspath')])],
            sourceSets:[common, web, jvm, debug]))
    "#;
    let consumer = r#"
        def common = source('commonMain', [])
        def jvm = source('jvmMain', [common])
        def android = source('androidMain', [common])
        def debug = source('androidDebug', [android])
        def comp = { set, name, classpath, sets ->
            new Expando(name:name, defaultSourceSet:set,
                compileDependencyConfigurationName:classpath, allKotlinSourceSets:sets)
        }
        extensions.add('kotlin', new Expando(
            targets:[
                new Expando(platformType:'common',
                    compilations:[comp(common, 'main', 'metadata', [common])]),
                new Expando(platformType:'jvm',
                    compilations:[comp(jvm, 'main', 'jvmCompileClasspath', [jvm, common])]),
                new Expando(platformType:'androidJvm', compilations:[
                    comp(debug, 'debug', 'debugCompileClasspath', [debug, android, common])])],
            sourceSets:[common, jvm, android, debug]))
    "#;
    let all = kmp_consumer_classpaths(
        producer,
        consumer,
        &[
            "commonMainResolvableDependenciesMetadata=metadata",
            "jvmMainResolvableDependenciesMetadata=metadata",
            "jvmCompileClasspath=jvm",
            "androidMainResolvableDependenciesMetadata=metadata",
            "debugCompileClasspath=android",
        ],
    );
    assert_eq!(classpath_of(&all, "commonMain"), &edge("commonMain"));
    assert_eq!(classpath_of(&all, "jvmMain"), &edge("jvmMain"));
    assert_eq!(classpath_of(&all, "androidMain"), &edge("androidDebug"));
    assert_eq!(classpath_of(&all, "androidDebug"), &edge("androidDebug"));
}

/// With no `commonMain`, the metadata jar still has one deterministic
/// owner: the first source set, by name, that has no parent among the
/// target's own.
///
/// Runs the real init script, so it needs `gradle` on `PATH`.
#[test]
fn kmp_metadata_jar_has_one_owner_without_a_common_main() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let producer = r#"
        def first = source('sharedMain', [])
        def second = source('nativeMain', [])
        def comps = [first, second].collect { new Expando(name:'main', defaultSourceSet:it,
            output:new Expando(classesDirs:files())) }
        extensions.add('kotlin', new Expando(
            targets:[new Expando(platformType:'common', artifactsTaskName:'metadataJar',
                compilations:comps)],
            sourceSets:[first, second]))
    "#;
    let consumer = r#"
        def common = source('commonMain', [])
        def comp = new Expando(name:'main', defaultSourceSet:common,
            compileDependencyConfigurationName:'metadata', allKotlinSourceSets:[common])
        extensions.add('kotlin', new Expando(
            targets:[new Expando(platformType:'common', compilations:[comp])],
            sourceSets:[common]))
    "#;
    let all = kmp_consumer_classpaths(
        producer,
        consumer,
        &["commonMainResolvableDependenciesMetadata=metadata"],
    );
    assert_eq!(classpath_of(&all, "commonMain"), &edge("nativeMain"));
}

#[test]
fn kotlin_extension_reports_source_sets_and_generated_roots_without_java() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for path in [
        "src/commonMain/kotlin",
        "src/jvmMain/kotlin",
        "src/androidMain/kotlin",
        "build/generated/ksp/metadata/commonMain/kotlin",
        "build/custom/kotlin",
    ] {
        std::fs::create_dir_all(root.join(path)).unwrap();
    }
    std::fs::write(root.join("settings.gradle"), "rootProject.name = 'sets'").unwrap();
    std::fs::write(
        root.join("gradle.properties"),
        "org.gradle.warning.mode=fail\n",
    )
    .unwrap();
    std::fs::write(root.join("build.gradle"),r#"
        def source = { n, parents ->
            new Expando(name:n, dependsOn:parents, kotlin:new Expando(srcDirs:[file("src/$n/kotlin")]))
        }
        def common = source('commonMain',[])
        def jvm = source('jvmMain',[common])
        def wasm = source('wasmJsMain',[common])
        def android = source('androidMain',[common])
        def debug = source('androidDebug',[android])
        tasks.register('kspKotlinJvm') {
            ext.kotlinOutputDir = file('build/custom/kotlin')
        }
        class CompilerPluginConfig {
            Map allOptions() { [compose:[new Expando(key:'key', value:'value')]] }
        }
        def plugins = objects.listProperty(CompilerPluginConfig)
        plugins.add(new CompilerPluginConfig())
        def options = new Expando(freeCompilerArgs:['-Xcontext-parameters'], jvmDefault:'ENABLE')
        def prepareLibrary = { taskName, filename ->
            tasks.register(taskName) {
                def output = layout.buildDirectory.file(filename)
                outputs.file(output)
                doLast { output.get().asFile.text = 'fixture' }
            }
        }
        def jvmLibrary = prepareLibrary('prepareJvmLibrary', 'jvm-library.jar')
        def androidLibrary = prepareLibrary('prepareAndroidLibrary', 'android-library.jar')
        def taskModel = tasks.register('compileKotlinJvm') {
            ext.compilerOptions = options
            ext.pluginOptions = plugins
            ext.libraries = files(jvmLibrary.map { it.outputs.files.singleFile })
            doLast { throw new GradleException('sync must not compile the fixture') }
        }
        tasks.register('compileAndroidMainKotlin') {
            ext.libraries = files(androidLibrary.map { it.outputs.files.singleFile })
            doLast { throw new GradleException('sync must not compile the fixture') }
        }
        def compilation = new Expando(defaultSourceSet:jvm,compileTaskProvider:taskModel)
        def platform = new Expando(platformType:'jvm', compilations:[compilation])
        class BrokenTarget {
            String platformType = 'jvm'
            def getCompilations() { throw new NoSuchMethodError("incompatible KGP") }
        }
        class BrokenSet {
            def getName() { throw new LinkageError("incompatible source set") }
        }
        def androidTarget = new Expando(platformType:'androidJvm',
            compilations:[new Expando(defaultSourceSet:debug, allKotlinSourceSets:[common,android,debug])])
        def wasmTarget = new Expando(platformType:'wasm',
            compilations:[new Expando(defaultSourceSet:wasm)])
        extensions.add('kotlin',new Expando(kotlinPluginVersion:'2.0.0',
            targets:[new BrokenTarget(),platform,androidTarget,wasmTarget],
            sourceSets:[new BrokenSet(),common,jvm,android,debug,wasm]))
    "#).unwrap();
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let module = &model.modules[0];
    let jvm = module
        .compilations
        .iter()
        .find(|c| c.name == "jvmMain")
        .unwrap();
    assert_eq!(jvm.kmp_depends_on, ["commonMain"]);
    let set = |name: &str| module.compilations.iter().find(|c| c.name == name).unwrap();
    assert_eq!(
        module.compiler.as_ref().unwrap().kotlin_version.as_deref(),
        Some("2.0.0")
    );
    // A broken target and a broken source-set getter precede the
    // working siblings. Both independent producers must still run.
    for (name, archive) in [
        ("jvmMain", "jvm-library.jar"),
        ("androidMain", "android-library.jar"),
    ] {
        assert!(root.join("build").join(archive).is_file(), "{archive}");
        assert!(
            set(name).classpath.iter().any(|entry| match entry {
                vlie_sync_core::ClasspathItem::Archive { index } => {
                    model.jar_pool[*index].path.ends_with(archive)
                }
                vlie_sync_core::ClasspathItem::Compilation { .. } => false,
            }),
            "{name}: {:?}",
            set(name).classpath
        );
    }
    let failures = format!("{:?}", model.failed_builds);
    assert!(failures.contains("incompatible KGP"), "{failures}");
    assert!(failures.contains("incompatible source set"), "{failures}");
    assert!(set("commonMain").kotlin_compiler_args.is_none());
    assert_eq!(
        set("commonMain").kmp_metadata_visibility,
        Some(vlie_core::KmpMetadataVisibility::ResolvedPlatforms)
    );
    assert_eq!(
        set("androidMain").target_platform,
        vlie_core::TargetPlatform::Android
    );
    assert_eq!(
        set("wasmJsMain").target_platform,
        vlie_core::TargetPlatform::Wasm
    );
    assert!(
        set("commonMain")
            .source_roots
            .iter()
            .any(|r| r == "build/generated/ksp/metadata/commonMain/kotlin")
    );
    assert!(jvm.source_roots.iter().any(|r| r == "build/custom/kotlin"));
    assert_eq!(
        jvm.kotlin_compiler_args.as_ref().unwrap().as_slice(),
        [
            "-jvm-default",
            "enable",
            "-Xcontext-parameters",
            "-P",
            "plugin:compose:key=value"
        ]
    );
    assert!(
        module
            .source_roots
            .iter()
            .any(|r| r.generated && r.language.as_deref() == Some("kotlin"))
    );
}

/// A platform compilation records the variant its compile classpath
/// resolved each Kotlin library to, as Gradle's module metadata names
/// it, and leaves out a library whose variant has no Kotlin platform.
/// It is marked as its compilation's default source set, which the
/// shared `commonMain` is not.
#[test]
fn a_platform_compilation_records_the_kotlin_variant_of_each_library() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for path in ["src/commonMain/kotlin", "src/jvmMain/kotlin"] {
        std::fs::create_dir_all(root.join(path)).unwrap();
    }
    // A Maven repository holding a multiplatform library, whose root
    // module's jvm variant is available at its jvm module, and a plain
    // library, as Gradle publishes them.
    let publish = |group: &str, name: &str, variants: Option<serde_json::Value>| {
        let dir = root.join("repo").join(group).join(name).join("1.0");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(format!("{name}-1.0.pom")),
            format!(
                "<project><modelVersion>4.0.0</modelVersion><groupId>{group}</groupId>\
                 <artifactId>{name}</artifactId><version>1.0</version></project>"
            ),
        )
        .unwrap();
        std::fs::write(dir.join(format!("{name}-1.0.jar")), b"").unwrap();
        // Gradle reads module metadata whose first key is `formatVersion`.
        if let Some(variants) = variants {
            let module = format!(
                r#"{{"formatVersion":"1.1","component":{{"group":"{group}","module":"{name}","version":"1.0"}},"variants":{variants}}}"#
            );
            std::fs::write(dir.join(format!("{name}-1.0.module")), module).unwrap();
        }
    };
    let attributes = serde_json::json!({
        "org.gradle.usage": "java-api",
        "org.jetbrains.kotlin.platform.type": "jvm"
    });
    publish(
        "fixture",
        "kmplib",
        Some(serde_json::json!([{
            "name": "jvmApiElements-published",
            "attributes": attributes,
            "available-at": {"url": "../../kmplib-jvm/1.0/kmplib-jvm-1.0.module",
                "group": "fixture", "module": "kmplib-jvm", "version": "1.0"}
        }])),
    );
    publish(
        "fixture",
        "kmplib-jvm",
        Some(serde_json::json!([{
            "name": "jvmApiElements-published",
            "attributes": attributes,
            "files": [{"name": "kmplib-jvm-1.0.jar", "url": "kmplib-jvm-1.0.jar"}]
        }])),
    );
    publish("plain", "lib", None);
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'variants'",
    )
    .unwrap();
    std::fs::write(root.join("build.gradle"), r#"
        repositories {
            maven {
                url = uri('repo')
                metadataSources { gradleMetadata(); mavenPom() }
            }
        }
        def platformType = Attribute.of('org.jetbrains.kotlin.platform.type', String)
        configurations {
            jvmCompileClasspath {
                canBeResolved = true
                canBeConsumed = false
                attributes {
                    attribute(platformType, 'jvm')
                    attribute(Usage.USAGE_ATTRIBUTE, objects.named(Usage, 'java-api'))
                }
            }
        }
        dependencies {
            jvmCompileClasspath 'fixture:kmplib:1.0'
            jvmCompileClasspath 'plain:lib:1.0'
        }
        def source = { n, parents ->
            new Expando(name:n, dependsOn:parents, kotlin:new Expando(srcDirs:[file("src/$n/kotlin")]))
        }
        def common = source('commonMain',[])
        def jvm = source('jvmMain',[common])
        def compilation = new Expando(defaultSourceSet:jvm, compileDependencyConfigurationName:'jvmCompileClasspath')
        def platform = new Expando(platformType:'jvm', compilations:[compilation])
        extensions.add('kotlin',new Expando(kotlinPluginVersion:'2.4.20', targets:[platform],
            sourceSets:[common,jvm]))
    "#).unwrap();
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let set = |name: &str| {
        model.modules[0]
            .compilations
            .iter()
            .find(|c| c.name == name)
            .unwrap()
            .clone()
    };
    let variant = vec!["jvmApiElements-published".to_owned()];
    assert_eq!(
        set("jvmMain").kmp_variants,
        Some(std::collections::BTreeMap::from([
            ("fixture:kmplib".to_owned(), variant.clone()),
            ("fixture:kmplib-jvm".to_owned(), variant),
        ]))
    );
    assert_eq!(set("commonMain").kmp_variants, None);
    assert_eq!(
        set("commonMain").kmp_metadata_visibility,
        Some(vlie_core::KmpMetadataVisibility::AllPlatforms)
    );
    assert_eq!(set("jvmMain").kmp_metadata_visibility, None);
    assert!(set("jvmMain").kmp_default_source_set);
    assert!(!set("commonMain").kmp_default_source_set);
}

#[test]
fn android_main_uses_the_debug_kotlin_task_and_its_generated_outputs() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for path in [
        "src/main/kotlin",
        "build/generated/ksp/debug/kotlin",
        "build/generated/source/kapt/debug",
        "build/generated/data_binding_base_class_source_out/debug/out",
        "build/intermediates/compile_r_class_jar/debug",
    ] {
        std::fs::create_dir_all(root.join(path)).unwrap();
    }
    let resources = root.join("build/intermediates/compile_r_class_jar/debug/R.jar");
    std::fs::write(&resources, []).unwrap();
    std::fs::write(root.join("settings.gradle"), "rootProject.name = 'mobile'").unwrap();
    std::fs::write(
        root.join("build.gradle"),
        r#"
        extensions.add('android',new Expando(sourceSets:[],bootClasspath:[]))
        def main = new Expando(name:'main', kotlin:new Expando(srcDirs:[file('src/main/kotlin')]))
        def release = new Expando(name:'release', kotlin:new Expando(srcDirs:[]))
        extensions.add('kotlin',new Expando(sourceSets:[main,release]))
        tasks.register('kspReleaseKotlin') { doLast { throw new GradleException('wrong variant') } }
        tasks.register('compileDebugKotlin') {
            ext.destinationDirectory = file('build/classes/kotlin/debug')
            ext.kotlinOptions = new Expando(languageVersion:'2.2',jvmTarget:'17',
                freeCompilerArgs:['-Xjsr305=strict'])
        }
        "#,
    )
    .unwrap();
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let module = &model.modules[0];
    let main = module
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .unwrap();
    assert_eq!(main.target_platform, vlie_core::TargetPlatform::Android);
    assert!(main.other_outputs.iter().any(|output| {
        output.compiler == "kotlinc"
            && Path::new(&output.path) == root.join("build/classes/kotlin/debug")
    }));
    assert!(module.compilations.iter().all(|c| c.name != "release"));
    assert_eq!(
        main.kotlin_compiler_args.as_ref().unwrap(),
        &[
            "-language-version",
            "2.2",
            "-jvm-target",
            "17",
            "-Xjsr305=strict"
        ]
    );
    for (dir, language) in [
        ("ksp/debug/kotlin", "kotlin"),
        ("source/kapt/debug", "java"),
        ("data_binding_base_class_source_out/debug/out", "java"),
    ] {
        let path = format!("build/generated/{dir}");
        assert!(main.source_roots.contains(&path), "{path}");
        assert!(
            module
                .source_roots
                .iter()
                .any(|r| r.path == path && r.generated && r.language.as_deref() == Some(language))
        );
    }
    assert!(
        model
            .jar_pool
            .iter()
            .any(|a| Path::new(&a.path) == resources)
    );
}

/// A module records the version of the compiler that builds it: the one its
/// build sets, else its Kotlin plugin's, and none where neither is stated.
#[test]
fn each_module_records_its_kotlin_compiler_version() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'compilers'\n\
         include ':plugin', ':replaced', ':compiler', ':failing', ':unreadable', ':unstated'",
    )
    .unwrap();
    // A plugin that fails to say its version.
    let failing = r#"apply plugin: new GroovyClassLoader(getClass().classLoader).parseClass('''
package org.jetbrains.kotlin.gradle.plugin
class Applied implements org.gradle.api.Plugin<org.gradle.api.Project> {
    void apply(org.gradle.api.Project project) {}
}
class KotlinPluginWrapperKt {
    static getKotlinPluginVersion(project) { throw new IllegalStateException('no version') }
}
''')
"#;
    for (module, versions) in [
        ("plugin", "kotlinPluginVersion:'2.4.20',"),
        (
            "replaced",
            "kotlinPluginVersion:'2.4.20', compilerVersion:provider { '2.3.21' },",
        ),
        ("compiler", "compilerVersion:provider { '2.3.21' },"),
        ("failing", "compilerVersion:provider { '2.3.21' },"),
        (
            "unreadable",
            "kotlinPluginVersion:'2.4.20', \
             compilerVersion:provider { throw new IllegalStateException('no compiler') },",
        ),
        ("unstated", ""),
    ] {
        std::fs::create_dir_all(root.join(module).join("src/main/kotlin")).unwrap();
        std::fs::write(
            root.join(module).join("build.gradle"),
            format!(
                "{}def main = new Expando(name:'main', dependsOn:[],\n\
                 kotlin:new Expando(srcDirs:[file('src/main/kotlin')]))\n\
                 extensions.add('kotlin', new Expando({versions}\n\
                 targets:[new Expando(platformType:'jvm',\n\
                 compilations:[new Expando(defaultSourceSet:main)])], sourceSets:[main]))\n",
                if module == "failing" { failing } else { "" }
            ),
        )
        .unwrap();
    }
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let version = |id: &str| {
        let module = model
            .modules
            .iter()
            .find(|m| m.path.as_deref() == Some(id))
            .unwrap();
        let compiler = module.compiler.as_ref();
        compiler.and_then(|compiler| compiler.kotlin_version.as_deref())
    };
    assert_eq!(version("plugin"), Some("2.4.20"));
    assert_eq!(version("replaced"), Some("2.3.21"));
    assert_eq!(version("compiler"), Some("2.3.21"));
    // The compiler that a build names doesn't depend on its plugin's version,
    // nor does the plugin's version stand for one that can't be read.
    assert_eq!(version("failing"), Some("2.3.21"));
    assert_eq!(version("unreadable"), None);
    let report = &model.failed_builds[0].error;
    assert!(report.contains("no version"), "{report}");
    assert!(report.contains("no compiler"), "{report}");
    assert_eq!(version("unstated"), None);
}
