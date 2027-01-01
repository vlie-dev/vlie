// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolution of the Android platform SDK and of modules without sources.

use super::*;

/// Android's declared platform is a compilation input, including for KMP.
#[test]
fn android_sdk_is_a_compilation_input() {
    let build = r#"
        def source = { n -> new Expando(name:n, dependsOn:[],
            kotlin:new Expando(srcDirs:[file("src/$n/kotlin")])) }
        def android = source('androidMain')
        def jvm = source('jvmMain')
        def compilation = { ss -> new Expando(name:'main', defaultSourceSet:ss,
            allKotlinSourceSets:[ss], compileDependencyConfigurationName:"${ss.name}Classpath") }
        ['androidMainClasspath', 'jvmMainClasspath'].each { configurations.create(it) }
        configurations.create('jvmApiElements') { canBeConsumed = true; canBeResolved = false }
        extensions.add('kotlin', new Expando(sourceSets:[android,jvm], targets:[
            new Expando(platformType:'androidJvm', compilations:[compilation(android)]),
            new Expando(platformType:'jvm', compilations:[compilation(jvm)])]))
        def javaMain = new Expando(name:'main', java:new Expando(srcDirs:[file('src/main/java')]))
        extensions.add('android', new Expando(sourceSets:[javaMain], compileSdk:31,
            sdkDirectory:file('sdk'), bootClasspath:[]))
        def platformJar = file('sdk/platforms/android-31/android.jar')
        if (platformJar.isFile()) {
            def stub = file('sdk/stub/android/util/Log.java')
            stub.parentFile.mkdirs()
            stub.text = 'package android.util; public class Log { ' +
                'public static int d(String tag, String message) { return 0; } }'
            def classes = file('sdk/classes')
            classes.mkdirs()
            assert javax.tools.ToolProvider.getSystemJavaCompiler().run(null, null, null,
                '-d', classes.absolutePath, stub.absolutePath) == 0
            platformJar.delete()
            ant.jar(destfile:platformJar, basedir:classes)
        }
    "#;
    let sources = [
        (
            "src/androidMain/kotlin/A.kt",
            "import android.util.Log\nfun log() = Log.d(\"tag\", \"value\")",
        ),
        ("src/jvmMain/kotlin/J.kt", "class J"),
        ("src/main/java/A.java", "class A {}"),
    ];
    let mut available = sources.to_vec();
    available.push(("sdk/platforms/android-31/android.jar", ""));
    let mut missing = sources.to_vec();
    missing.push(("sdk/platforms/android-32/android.jar", ""));
    let Some((_tmp, root, config)) = sync_modules(&[
        module("missing", build, &missing),
        module("available", build, &available),
        module(
            "mixed",
            &format!("plugins {{ id 'java' }}\n{build}"),
            &missing,
        ),
    ]) else {
        return;
    };
    for (id, incomplete) in [(":missing", true), (":available", false)] {
        let module = config.modules.iter().find(|m| m.id == id).unwrap();
        for name in ["main", "androidMain", "jvmMain"] {
            let comp = module.compilations.iter().find(|c| c.name == name).unwrap();
            assert_eq!(
                comp.classpath_incomplete,
                incomplete && name != "jvmMain",
                "{id}/{name}"
            );
            let archives = module.compilation_archives(&config, comp);
            let sdk = root
                .join(id.trim_start_matches(':'))
                .join("sdk/platforms/android-31/android.jar");
            assert_eq!(
                archives.contains(&sdk),
                !incomplete && name != "jvmMain",
                "{id}/{name}: {archives:?}"
            );
        }
    }
    let mixed = config.modules.iter().find(|m| m.id == ":mixed").unwrap();
    for comp in &mixed.compilations {
        assert_eq!(
            comp.classpath_incomplete,
            comp.name == "androidMain",
            "{}",
            comp.name
        );
    }
    let report = report(&config, ".");
    assert!(line(report, ":mixed").contains("Android SDK android-31"));
    assert!(line(report, ":missing").contains("Android SDK android-31"));
    assert!(line_of(report, ":available").is_none(), "{report}");
}

/// Resource-only and empty modules read no archives or source JARs unless
/// another module needs them.
#[test]
fn source_less_modules_skip_classpath_and_sources_resolution() {
    let build = r#"
        plugins { id 'java' }
        repositories { maven { url = uri('repo') } }
        dependencies { implementation "${project.name}:lib:1" }
    "#;
    let mut modules = Vec::new();
    for name in [
        "resources",
        "empty",
        "producer",
        "kotlin-only",
        "kotlin-resources",
        "generated-kotlin",
        "outside",
    ] {
        let artifacts = published(name, "1");
        let sources = format!("repo/{name}/lib/1/lib-1-sources.jar");
        let mut files = vec![
            (artifacts[0].0.as_str(), artifacts[0].1.as_str()),
            (artifacts[1].0.as_str(), artifacts[1].1.as_str()),
            (sources.as_str(), ""),
        ];
        if matches!(name, "resources" | "kotlin-resources") {
            files.push(("src/main/resources/data.txt", "data"));
        }
        if matches!(name, "kotlin-only" | "kotlin-resources") {
            files.push(("src/main/kotlin/K.kt", "class K"));
        }
        if name == "generated-kotlin" {
            files.push(("build/generated/ksp/main/kotlin/K.kt", "class K"));
        }
        let build = if matches!(
            name,
            "kotlin-only" | "kotlin-resources" | "generated-kotlin" | "outside"
        ) {
            let root = if name == "outside" {
                "rootProject.projectDir.parentFile"
            } else {
                "file('src/main/kotlin')"
            };
            format!(
                "{build}\n def main = new Expando(name:'main', dependsOn:[], \
                 kotlin:new Expando(srcDirs:[{root}]))\n\
                 extensions.add('kotlin', new Expando(sourceSets:[main]))"
            )
        } else if name == "empty" {
            format!(
                "{build}\nconfigurations {{ custom; compileClasspath.extendsFrom custom }}\n\
                 dependencies {{ custom project(':consumer') }}"
            )
        } else {
            build.to_string()
        };
        modules.push(module(name, &build, &files));
    }
    modules.push(module(
        "consumer",
        "plugins { id 'java' }; dependencies { implementation project(':producer') }",
        &[("src/main/java/A.java", "class A {}")],
    ));
    let Some((_tmp, root, config)) = sync_modules(&modules) else {
        return;
    };
    for (name, needed) in [
        ("resources", false),
        ("empty", false),
        ("producer", true),
        ("kotlin-only", true),
        ("kotlin-resources", true),
        ("generated-kotlin", true),
        ("outside", false),
    ] {
        let m = config
            .modules
            .iter()
            .find(|m| m.id == format!(":{name}"))
            .unwrap();
        assert_eq!(!m.module_archives(&config).is_empty(), needed, "{name}");
        let gav = format!("{name}:lib:1");
        let jar = config.jar_pool.iter().find(|a| a.id == gav);
        assert_eq!(jar.is_some(), needed, "{name}");
        if let Some(jar) = jar {
            let sources = root
                .join(name)
                .join(format!("repo/{name}/lib/1/lib-1-sources.jar"));
            assert_eq!(
                jar.source_path.as_deref().map(Path::new),
                Some(sources.as_path())
            );
            if matches!(
                name,
                "kotlin-only" | "kotlin-resources" | "generated-kotlin"
            ) {
                let compilation = m.compilations.iter().find(|c| c.name == "main").unwrap();
                assert!(
                    m.compilation_archives(&config, compilation)
                        .contains(&PathBuf::from(&jar.path))
                );
            }
        }
    }

    let empty = config.modules.iter().find(|m| m.id == ":empty").unwrap();
    assert!(empty.module_deps.iter().any(|edge| edge.id == ":consumer"));

    // Recompute after a source root appears and the producer loses its reader.
    std::fs::create_dir_all(root.join("empty/src/main/java")).unwrap();
    std::fs::write(root.join("empty/src/main/java/E.java"), "class E {}").unwrap();
    std::fs::write(root.join("consumer/build.gradle"), "plugins { id 'java' }").unwrap();
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let updated = sync_gradle(
        &root,
        &options.with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted),
    )
    .unwrap();
    assert!(
        updated
            .jar_pool
            .iter()
            .any(|a| a.id == "empty:lib:1" && a.source_path.is_some())
    );
    assert!(!updated.jar_pool.iter().any(|a| a.id == "producer:lib:1"));
}
