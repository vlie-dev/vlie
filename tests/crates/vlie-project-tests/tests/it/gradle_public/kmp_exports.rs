// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for exporting consumer-visible JVM API classpaths from
//! Kotlin Multiplatform Gradle producers (`jvmMain` / `jvmApiElements`).

use vlie_fixtures::testing::lacks;

use super::sync_gradle;
use vlie_sync_core::SyncOptions;
use vlie_sync_core::config::ClasspathItem;

/// A Kotlin Multiplatform producer with a JVM target exports its `jvmMain`
/// compilation and consumer-visible `jvmApiElements` archives into
/// `exported_classpath`, excluding private implementation archives.
///
/// Runs the real init script, so it needs `gradle` on `PATH`.
#[test]
fn kmp_producer_exports_jvm_api_classpath() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("producer/src/commonMain/kotlin")).unwrap();
    std::fs::create_dir_all(root.join("producer/src/jvmMain/kotlin")).unwrap();
    let api_jar = root.join("libs/api-lib.jar");
    let impl_jar = root.join("libs/private-impl.jar");
    std::fs::create_dir_all(root.join("libs")).unwrap();
    std::fs::write(&api_jar, b"jar").unwrap();
    std::fs::write(&impl_jar, b"jar").unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'kmp-export'\ninclude ':producer'",
    )
    .unwrap();
    std::fs::write(
        root.join("producer/build.gradle"),
        format!(
            r#"
            def source = {{ n, parents ->
                new Expando(name:n, dependsOn:parents,
                    kotlin:new Expando(srcDirs:[file("src/$n/kotlin")]))
            }}
            def jvmJar = tasks.register('jvmJar', Jar) {{
                archiveFileName = 'producer-jvm.jar'
                destinationDirectory = layout.buildDirectory.dir('libs')
            }}
            configurations.create('jvmApiElements') {{
                canBeConsumed = true
                canBeResolved = false
                attributes.attribute(
                    org.gradle.api.attributes.Usage.USAGE_ATTRIBUTE,
                    objects.named(org.gradle.api.attributes.Usage,
                        org.gradle.api.attributes.Usage.JAVA_API)
                )
                attributes.attribute(
                    org.gradle.api.attributes.java.TargetJvmEnvironment.TARGET_JVM_ENVIRONMENT_ATTRIBUTE,
                    objects.named(org.gradle.api.attributes.java.TargetJvmEnvironment,
                        org.gradle.api.attributes.java.TargetJvmEnvironment.STANDARD_JVM)
                )
                outgoing.artifact(jvmJar)
            }}
            configurations.create('jvmCompileClasspath') {{
                canBeResolved = true
                canBeConsumed = false
            }}
            dependencies {{
                jvmApiElements files('{}')
                jvmCompileClasspath files('{}', '{}')
            }}
            def common = source('commonMain', [])
            def jvm = source('jvmMain', [common])
            def comp = {{ set, name, classpath ->
                new Expando(name:name, defaultSourceSet:set,
                    compileDependencyConfigurationName:classpath,
                    output:new Expando(classesDirs:files()))
            }}
            extensions.add('kotlin', new Expando(
                targets:[
                    new Expando(platformType:'common', compilations:[comp(common, 'main', 'metadata')]),
                    new Expando(platformType:'jvm', artifactsTaskName:'jvmJar',
                        apiElementsConfigurationName:'jvmApiElements',
                        compilations:[comp(jvm, 'main', 'jvmCompileClasspath')])
                ],
                sourceSets:[common, jvm]))
            "#,
            api_jar.display(),
            api_jar.display(),
            impl_jar.display(),
        ),
    )
    .unwrap();

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let producer = model.modules.iter().find(|m| m.id == ":producer").unwrap();
    assert!(!producer.exported_classpath_incomplete);
    assert_eq!(
        producer.exported_classpath.first(),
        Some(&ClasspathItem::Compilation {
            module: ":producer".into(),
            compilation: "jvmMain".into(),
        })
    );
    let exported_paths: Vec<&str> = producer
        .exported_classpath
        .iter()
        .filter_map(|item| match item {
            ClasspathItem::Archive { index } => model.jar_pool.get(*index).map(|d| d.path.as_str()),
            ClasspathItem::Compilation { .. } => None,
        })
        .collect();
    assert!(
        exported_paths.iter().any(|p| p.ends_with("api-lib.jar")),
        "exported_classpath must include jvmApiElements archive: {exported_paths:?}"
    );
    assert!(
        !exported_paths
            .iter()
            .any(|p| p.ends_with("private-impl.jar")),
        "exported_classpath must exclude private implementation archive: {exported_paths:?}"
    );
}

/// When a KMP producer's `jvmApiElements` configuration has an unresolvable
/// API dependency, Gradle sync still exports the resolved portion, marks
/// `exported_classpath_incomplete: true`, marks `jvmMain` incomplete, and
/// reports the failing coordinate in `failed_builds` (`REQ-8661`).
///
/// Runs the real init script, so it needs `gradle` on `PATH`.
#[test]
fn kmp_producer_with_failing_api_dependency_marks_exported_classpath_incomplete() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("producer/src/commonMain/kotlin")).unwrap();
    std::fs::create_dir_all(root.join("producer/src/jvmMain/kotlin")).unwrap();
    let api_jar = root.join("libs/api-lib.jar");
    std::fs::create_dir_all(root.join("libs")).unwrap();
    std::fs::write(&api_jar, b"jar").unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'kmp-export-broken'\ninclude ':producer'",
    )
    .unwrap();
    std::fs::write(
        root.join("producer/build.gradle"),
        format!(
            r#"
            def source = {{ n, parents ->
                new Expando(name:n, dependsOn:parents,
                    kotlin:new Expando(srcDirs:[file("src/$n/kotlin")]))
            }}
            def jvmJar = tasks.register('jvmJar', Jar) {{
                archiveFileName = 'producer-jvm.jar'
                destinationDirectory = layout.buildDirectory.dir('libs')
            }}
            configurations.create('jvmApiElements') {{
                canBeConsumed = true
                canBeResolved = false
                attributes.attribute(
                    org.gradle.api.attributes.Usage.USAGE_ATTRIBUTE,
                    objects.named(org.gradle.api.attributes.Usage,
                        org.gradle.api.attributes.Usage.JAVA_API)
                )
                attributes.attribute(
                    org.gradle.api.attributes.java.TargetJvmEnvironment.TARGET_JVM_ENVIRONMENT_ATTRIBUTE,
                    objects.named(org.gradle.api.attributes.java.TargetJvmEnvironment,
                        org.gradle.api.attributes.java.TargetJvmEnvironment.STANDARD_JVM)
                )
                outgoing.artifact(jvmJar)
            }}
            configurations.create('jvmCompileClasspath') {{
                canBeResolved = true
                canBeConsumed = false
            }}
            dependencies {{
                jvmApiElements files('{}')
                jvmApiElements 'org.missing:broken-api:9.9.9'
                jvmCompileClasspath files('{}')
            }}
            def common = source('commonMain', [])
            def jvm = source('jvmMain', [common])
            def comp = {{ set, name, classpath ->
                new Expando(name:name, defaultSourceSet:set,
                    compileDependencyConfigurationName:classpath,
                    output:new Expando(classesDirs:files()))
            }}
            extensions.add('kotlin', new Expando(
                targets:[
                    new Expando(platformType:'common', compilations:[comp(common, 'main', 'metadata')]),
                    new Expando(platformType:'jvm', artifactsTaskName:'jvmJar',
                        apiElementsConfigurationName:'jvmApiElements',
                        compilations:[comp(jvm, 'main', 'jvmCompileClasspath')])
                ],
                sourceSets:[common, jvm]))
            "#,
            api_jar.display(),
            api_jar.display(),
        ),
    )
    .unwrap();

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let producer = model.modules.iter().find(|m| m.id == ":producer").unwrap();
    assert!(
        producer.exported_classpath_incomplete,
        "failed API dependency must mark exported_classpath_incomplete"
    );
    assert!(!model.is_complete());
    assert!(
        model.failed_builds.iter().any(|f| {
            f.error.contains("org.missing:broken-api:9.9.9") && f.error.contains("exportedApi")
        }),
        "failed API dependency must be reported under exportedApi in failed_builds: {:?}",
        model.failed_builds
    );
    let jvm_main = producer
        .compilations
        .iter()
        .find(|c| c.name == "jvmMain")
        .unwrap();
    assert!(
        !jvm_main.classpath_incomplete,
        "export resolution failure must not mark the producer's own jvmMain compilation incomplete"
    );
    let exported_paths: Vec<&str> = producer
        .exported_classpath
        .iter()
        .filter_map(|item| match item {
            ClasspathItem::Archive { index } => model.jar_pool.get(*index).map(|d| d.path.as_str()),
            ClasspathItem::Compilation { .. } => None,
        })
        .collect();
    assert!(
        exported_paths.iter().any(|p| p.ends_with("api-lib.jar")),
        "resolved portion of jvmApiElements must still be exported: {exported_paths:?}"
    );
}

/// When repositories are declared only in a subproject (not in the root
/// project), exported API resolution runs on the owning project so external
/// `api` dependencies resolve cleanly without marking the model incomplete.
///
/// Runs the real init script, so it needs `gradle` on `PATH`.
#[test]
fn subproject_only_repositories_resolve_exported_api_classpath() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let repo_dir = root.join("local-repo/org/example/ext-api/1.0");
    std::fs::create_dir_all(&repo_dir).unwrap();
    std::fs::write(repo_dir.join("ext-api-1.0.jar"), b"jar").unwrap();
    std::fs::write(
        repo_dir.join("ext-api-1.0.pom"),
        r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
          <modelVersion>4.0.0</modelVersion>
          <groupId>org.example</groupId>
          <artifactId>ext-api</artifactId>
          <version>1.0</version>
        </project>"#,
    )
    .unwrap();

    std::fs::create_dir_all(root.join("producer/src/main/java/example")).unwrap();
    std::fs::write(
        root.join("producer/src/main/java/example/Api.java"),
        "package example; public class Api {}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'subproject-repos'\ninclude ':producer'",
    )
    .unwrap();
    // Root build declares NO repositories; only `:producer` declares them.
    std::fs::write(
        root.join("producer/build.gradle"),
        format!(
            r#"
            plugins {{ id 'java-library' }}
            repositories {{
                maven {{ url = uri('{}') }}
            }}
            dependencies {{
                api 'org.example:ext-api:1.0'
            }}
            "#,
            root.join("local-repo").display(),
        ),
    )
    .unwrap();

    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let producer = model.modules.iter().find(|m| m.id == ":producer").unwrap();
    assert!(
        !producer.exported_classpath_incomplete,
        "subproject-only repository must resolve exported API cleanly: {:?}",
        model.failed_builds
    );
    assert!(
        model.is_complete(),
        "failed_builds: {:?}",
        model.failed_builds
    );
    let exported_paths: Vec<&str> = producer
        .exported_classpath
        .iter()
        .filter_map(|item| match item {
            ClasspathItem::Archive { index } => model.jar_pool.get(*index).map(|d| d.path.as_str()),
            ClasspathItem::Compilation { .. } => None,
        })
        .collect();
    assert!(
        exported_paths
            .iter()
            .any(|p| p.ends_with("ext-api-1.0.jar")),
        "exported_classpath must include external api jar: {exported_paths:?}"
    );
}

/// Libraries may contain a mapped task output that Gradle only exposes after
/// the producing task has completed in the current task graph.
#[test]
fn kmp_task_backed_libraries_are_available_in_model_run() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("src/nativeMain/kotlin")).unwrap();
    std::fs::write(root.join("src/nativeMain/kotlin/A.kt"), "class A").unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'native'\ninclude 'producer', 'jvm-producer'",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("jvm-producer/src/main/java")).unwrap();
    std::fs::write(root.join("jvm-producer/src/main/java/P.java"), "class P {}").unwrap();
    std::fs::write(
        root.join("jvm-producer/build.gradle"),
        r#"
        plugins { id 'java' }
        configurations.create('jvmArtifacts') { canBeConsumed = true; canBeResolved = false }
        def jar = tasks.register('jvmJar', Jar) {
            archiveFileName = 'jvm.jar'
            from sourceSets.main.output
            doLast { throw new GradleException('sync must not package the sibling JVM jar') }
        }
        tasks.named('compileJava') {
            doLast { throw new GradleException('sync must not compile the sibling JVM project') }
        }
        artifacts { jvmArtifacts jar }
    "#,
    )
    .unwrap();
    std::fs::create_dir_all(root.join("producer/src/commonMain/kotlin")).unwrap();
    std::fs::write(root.join("producer/src/commonMain/kotlin/B.kt"), "class B").unwrap();
    std::fs::write(
        root.join("producer/build.gradle"),
        r#"
        def metadata = tasks.register('allMetadataJar', Jar) {
            archiveFileName = 'metadata.jar'
            destinationDirectory = layout.buildDirectory.dir('libs')
            from file('src/commonMain/kotlin')
        }
        configurations.create('commonMainResolvableDependenciesMetadata')
        def main = new Expando(name:'commonMain', dependsOn:[],
            kotlin:new Expando(srcDirs:[file('src/commonMain/kotlin')]))
        def comp = new Expando(name:'main', defaultSourceSet:main,
            compileDependencyConfigurationName:'commonMainResolvableDependenciesMetadata',
            output:new Expando(classesDirs:files()))
        extensions.add('kotlin', new Expando(kotlinPluginVersion:'2.4.20',
            targets:[new Expando(platformType:'common', compilations:[comp],
                artifactsTaskName:'allMetadataJar')],
            sourceSets:[main]))
    "#,
    )
    .unwrap();
    std::fs::write(
        root.join("build.gradle"),
        r#"
        evaluationDependsOn(':producer')
        def metadata = project(':producer').tasks.named('allMetadataJar')
        def distribution = tasks.register('prepareDistribution') {
            def output = layout.buildDirectory.file('native.klib')
            outputs.file(output)
            doLast { output.get().asFile.text = 'fixture' }
        }
        def transformed = tasks.register('transformMetadata') {
            def output = layout.buildDirectory.file('transformed.klib')
            inputs.file(metadata.flatMap { it.archiveFile })
            outputs.file(output)
            doLast { output.get().asFile.text = 'transformed' }
        }
        configurations.create('nativeCompileClasspath')
        dependencies {
            nativeCompileClasspath project(path: ':jvm-producer', configuration: 'jvmArtifacts')
        }
        def unrelated = tasks.register('unrelatedPrerequisite') {
            outputs.file(layout.buildDirectory.file('unrelated'))
            doLast { throw new GradleException('sync must not run compiler prerequisites') }
        }
        def compile = tasks.register('compileKotlinNative') {
            dependsOn unrelated
            // Kotlin exposes some source-set libraries as callables that
            // return file collections containing mapped task providers.
            ext.libraries = files(({ files(distribution.map { it.outputs.files.singleFile }) }
                    as java.util.concurrent.Callable),
                metadata.map { it.archiveFile.get().asFile },
                ({ files(transformed.map { it.outputs.files.singleFile }) }
                    as java.util.concurrent.Callable),
                configurations.nativeCompileClasspath,
                configurations.nativeCompileClasspath.elements,
                configurations.nativeCompileClasspath.incoming.artifactView {}.files)
            doLast { throw new GradleException('sync must not compile the consumer') }
        }
        def main = new Expando(name:'nativeMain', dependsOn:[],
            kotlin:new Expando(srcDirs:[file('src/nativeMain/kotlin')]))
        def comp = new Expando(name:'main', defaultSourceSet:main,
            compileDependencyConfigurationName:'nativeCompileClasspath',
            compileTaskProvider:compile, output:new Expando(classesDirs:files()))
        extensions.add('kotlin', new Expando(kotlinPluginVersion:'2.4.20',
            targets:[new Expando(platformType:'native', compilations:[comp])],
            sourceSets:[main]))
        "#,
    )
    .unwrap();
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    assert!(model.failed_builds.is_empty(), "{:?}", model.failed_builds);
    let main = &model
        .modules
        .iter()
        .find(|module| module.id == ":")
        .unwrap()
        .compilations[0];
    assert!(!main.classpath_incomplete);
    for name in ["native.klib", "transformed.klib"] {
        assert!(
            main.classpath.iter().any(|item| match item {
                ClasspathItem::Archive { index } => model.jar_pool[*index].path.ends_with(name),
                ClasspathItem::Compilation { .. } => false,
            }),
            "missing {name}: {:?}",
            main.classpath
        );
    }
    assert!(main.classpath.contains(&ClasspathItem::Compilation {
        module: ":producer".into(),
        compilation: "commonMain".into(),
    }));
    assert!(main.classpath.contains(&ClasspathItem::Compilation {
        module: ":jvm-producer".into(),
        compilation: "main".into(),
    }));
}

/// The raw Android compile configuration cannot choose between a producer's
/// variants. Its Kotlin compile task supplies the disambiguated artifact view.
#[test]
fn android_compilation_uses_selected_class_artifact_view() {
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
        "rootProject.name = 'android'\ninclude 'producer', 'consumer'",
    );
    write("producer/raw.jar", "raw");
    write("producer/selected.jar", "classes");
    write(
        "producer/build.gradle",
        r#"
        def variant = Attribute.of('fixture.android.variant', String)
        ['raw', 'selected'].each { name ->
            configurations.create(name) {
                canBeConsumed = true
                canBeResolved = false
                attributes.attribute(Usage.USAGE_ATTRIBUTE, objects.named(Usage, Usage.JAVA_API))
                attributes.attribute(variant, name)
                outgoing.artifact(file("${name}.jar"))
            }
        }
    "#,
    );
    write("consumer/src/androidMain/kotlin/A.kt", "class A");
    write(
        "consumer/build.gradle",
        r#"
        def variant = Attribute.of('fixture.android.variant', String)
        configurations.create('androidCompileClasspath') {
            canBeConsumed = false
            // A consumer attribute makes Gradle use variant-aware selection.
            attributes.attribute(Usage.USAGE_ATTRIBUTE, objects.named(Usage, Usage.JAVA_API))
        }
        configurations.create('compilerClasspath') {
            canBeConsumed = false
            extendsFrom configurations.androidCompileClasspath
            attributes.attribute(Usage.USAGE_ATTRIBUTE, objects.named(Usage, Usage.JAVA_API))
            attributes.attribute(variant, 'selected')
        }
        dependencies { androidCompileClasspath project(':producer') }
        def compile = tasks.register('compileAndroidKotlin') {
            ext.libraries = configurations.compilerClasspath.incoming.artifactView {}.files
        }
        def main = new Expando(name:'androidMain', dependsOn:[],
            kotlin:new Expando(srcDirs:[file('src/androidMain/kotlin')]))
        def comp = new Expando(name:'main', defaultSourceSet:main,
            compileDependencyConfigurationName:'androidCompileClasspath',
            compileTaskProvider:compile, output:new Expando(classesDirs:files()))
        extensions.add('kotlin', new Expando(kotlinPluginVersion:'2.4.20',
            targets:[new Expando(platformType:'androidJvm', compilations:[comp])],
            sourceSets:[main]))
    "#,
    );
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    let consumer = model
        .modules
        .iter()
        .find(|module| module.id == ":consumer")
        .unwrap();
    let main = &consumer.compilations[0];
    assert!(!main.classpath_incomplete, "{:?}", model.failed_builds);
    let files: Vec<_> = main
        .classpath
        .iter()
        .filter_map(|item| match item {
            ClasspathItem::Archive { index } => Some(model.jar_pool[*index].path.as_str()),
            ClasspathItem::Compilation { .. } => None,
        })
        .collect();
    assert!(
        files.iter().any(|file| file.ends_with("selected.jar")),
        "{files:?}"
    );
    assert!(
        !files.iter().any(|file| file.ends_with("raw.jar")),
        "{files:?}"
    );
}

/// A strict compiler view may fail on one component while others resolve.
/// The empty compiler collection must use its configuration instead.
#[test]
fn android_library_view_preserves_partial_and_empty_classpaths() {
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
        "rootProject.name = 'android'\ninclude 'partial', 'empty'",
    );
    write("repo/org/fixture/healthy/1/healthy-1.jar", "fixture");
    write(
        "repo/org/fixture/healthy/1/healthy-1.pom",
        r#"
        <project><modelVersion>4.0.0</modelVersion><groupId>org.fixture</groupId>
        <artifactId>healthy</artifactId><version>1</version></project>
    "#,
    );
    for name in ["partial", "empty"] {
        write(&format!("{name}/src/androidMain/kotlin/A.kt"), "class A");
        write(&format!("{name}/local.jar"), "local");
        write(
            &format!("{name}/build.gradle"),
            r#"
            repositories { maven { url rootProject.file('repo') } }
            configurations.create('androidCompileClasspath')
            dependencies {
                androidCompileClasspath 'org.fixture:healthy:1'
                androidCompileClasspath files('local.jar')
                if (project.name == 'partial') androidCompileClasspath 'org.fixture:missing:1'
            }
            def compile = tasks.register('compileAndroidKotlin') {
                ext.libraries = project.name == 'partial'
                    ? files(configurations.androidCompileClasspath.incoming.artifactView {}.files)
                    : files()
            }
            def main = new Expando(name:'androidMain', dependsOn:[],
                kotlin:new Expando(srcDirs:[file('src/androidMain/kotlin')]))
            def comp = new Expando(name:'main', defaultSourceSet:main,
                compileDependencyConfigurationName:'androidCompileClasspath',
                compileTaskProvider:compile, output:new Expando(classesDirs:files()))
            extensions.add('kotlin', new Expando(kotlinPluginVersion:'2.4.20',
                targets:[new Expando(platformType:'androidJvm', compilations:[comp])],
                sourceSets:[main]))
        "#,
        );
    }
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    for (name, incomplete) in [(":partial", true), (":empty", false)] {
        let module = model
            .modules
            .iter()
            .find(|module| module.id == name)
            .unwrap();
        let main = &module.compilations[0];
        assert_eq!(
            main.classpath_incomplete, incomplete,
            "{name}: {:?}",
            model.failed_builds
        );
        let jars: Vec<_> = main
            .classpath
            .iter()
            .filter_map(|item| match item {
                ClasspathItem::Archive { index } => Some(&model.jar_pool[*index]),
                ClasspathItem::Compilation { .. } => None,
            })
            .collect();
        assert!(
            jars.iter().any(|jar| jar.path.ends_with("local.jar")),
            "{name}: {jars:?}"
        );
        assert!(
            jars.iter().any(|jar| jar.path.ends_with("healthy-1.jar")
                && jar.group == "org.fixture"
                && jar.artifact == "healthy"
                && jar.version == "1"),
            "{name}: {jars:?}"
        );
    }
    assert!(format!("{:?}", model.failed_builds).contains("org.fixture:missing:1"));
}

/// REQ-9995: `vliePrepareClasspath` must still schedule direct non-compile
/// KMP library producers (such as metadata archives and transformations) even
/// when they transitively depend on a metadata compile task.
#[test]
fn kmp_metadata_transformation_depending_on_compile_still_runs() {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("src/nativeMain/kotlin")).unwrap();
    std::fs::write(root.join("src/nativeMain/kotlin/A.kt"), "class A").unwrap();
    std::fs::create_dir_all(root.join("producer/src/commonMain/kotlin")).unwrap();
    std::fs::write(root.join("producer/src/commonMain/kotlin/B.kt"), "class B").unwrap();
    std::fs::write(
        root.join("settings.gradle"),
        "rootProject.name = 'kmp-meta'\ninclude 'producer'\n",
    )
    .unwrap();
    std::fs::write(
        root.join("producer/build.gradle"),
        r#"
        def compileMeta = tasks.register('compileCommonMainKotlinMetadata') {
            def out = layout.buildDirectory.file('classes/kotlin/metadata/commonMain/meta.klib')
            outputs.file(out)
            doLast {
                out.get().asFile.parentFile.mkdirs()
                out.get().asFile.text = 'meta'
            }
        }
        def metadata = tasks.register('allMetadataJar', Jar) {
            dependsOn compileMeta
            archiveFileName = 'metadata.jar'
            destinationDirectory = layout.buildDirectory.dir('libs')
            from compileMeta.map { it.outputs.files.singleFile }
        }
        configurations.create('commonMainResolvableDependenciesMetadata')
        def main = new Expando(name:'commonMain', dependsOn:[],
            kotlin:new Expando(srcDirs:[file('src/commonMain/kotlin')]))
        def comp = new Expando(name:'main', defaultSourceSet:main,
            compileDependencyConfigurationName:'commonMainResolvableDependenciesMetadata',
            output:new Expando(classesDirs:files()))
        extensions.add('kotlin', new Expando(kotlinPluginVersion:'2.4.20',
            targets:[new Expando(platformType:'common', compilations:[comp],
                artifactsTaskName:'allMetadataJar')],
            sourceSets:[main]))
    "#,
    )
    .unwrap();
    std::fs::write(
        root.join("build.gradle"),
        r#"
        evaluationDependsOn(':producer')
        def metadata = project(':producer').tasks.named('allMetadataJar')
        def transformed = tasks.register('transformMetadata') {
            def output = layout.buildDirectory.file('transformed.klib')
            inputs.file(metadata.flatMap { it.archiveFile })
            outputs.file(output)
            doLast {
                output.get().asFile.parentFile.mkdirs()
                output.get().asFile.text = 'transformed'
            }
        }
        configurations.create('nativeCompileClasspath')
        def compile = tasks.register('compileKotlinNative') {
            ext.libraries = files(transformed.map { it.outputs.files.singleFile })
        }
        def nativeMain = new Expando(name:'nativeMain', dependsOn:[],
            kotlin:new Expando(srcDirs:[file('src/nativeMain/kotlin')]))
        def comp = new Expando(name:'main', defaultSourceSet:nativeMain,
            compileDependencyConfigurationName:'nativeCompileClasspath',
            compileTaskProvider:compile, output:new Expando(classesDirs:files()))
        extensions.add('kotlin', new Expando(kotlinPluginVersion:'2.4.20',
            targets:[new Expando(platformType:'native', compilations:[comp])],
            sourceSets:[nativeMain]))
    "#,
    )
    .unwrap();
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let model = sync_gradle(&root, &options).unwrap();
    assert!(
        model.is_complete(),
        "sync must be complete: {:?}",
        model.failed_builds
    );
    let transformed = root.join("build/transformed.klib");
    assert!(
        transformed.is_file(),
        "KMP metadata transformation depending on compileCommonMainKotlinMetadata must run"
    );
    let root_module = model.modules.iter().find(|m| m.id == ":").unwrap();
    let native = root_module
        .compilations
        .iter()
        .find(|c| c.name == "nativeMain")
        .unwrap();
    assert!(
        root_module
            .compilation_archives(&model, native)
            .contains(&transformed),
        "transformed metadata klib must be on nativeMain classpath"
    );
}
