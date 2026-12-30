// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generation failure and Kotlin metadata resolution integration tests.

use super::*;

/// Real Gradle sync with annotation processors and a source generator:
/// - `:user-err` has a passing annotation processor and a user Java compile
///   error; its `main` compilation must remain complete.
/// - `:ap-err` has an annotation processor that fails; its `main` compilation
///   must be marked `generated_sources_incomplete`.
/// - `:gen-err` has a real source generator task that fails; its `main`
///   compilation must be marked `generated_sources_incomplete`.
#[test]
fn compile_error_keeps_dependencies_known_while_failed_processor_and_generator_mark_incomplete() {
    let ok_processor = r#"package proc;
import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.annotation.processing.SupportedSourceVersion;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedAnnotationTypes("*")
@SupportedSourceVersion(SourceVersion.RELEASE_17)
public class OkProcessor extends AbstractProcessor {
    @Override
    public boolean process(Set<? extends TypeElement> annotations, RoundEnvironment roundEnv) {
        return false;
    }
}
"#;
    let bad_processor = r#"package proc;
import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.annotation.processing.SupportedSourceVersion;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.TypeElement;

@SupportedAnnotationTypes("*")
@SupportedSourceVersion(SourceVersion.RELEASE_17)
public class BadProcessor extends AbstractProcessor {
    @Override
    public boolean process(Set<? extends TypeElement> annotations, RoundEnvironment roundEnv) {
        throw new RuntimeException("annotation processor boom");
    }
}
"#;
    let gen_build = r#"plugins { id 'java' }
def gen = tasks.register('generateSources') {
    def outDir = layout.buildDirectory.dir('generated/sources/gen')
    outputs.dir(outDir)
    doLast {
        throw new GradleException('generator failed')
    }
}
sourceSets.main.java.srcDir(gen)
"#;
    let Some((_tmp, _root, config)) = sync_build(&[
        (
            "settings.gradle",
            "rootProject.name = 'compile-vs-gen'\n\
             include 'ok-proc', 'bad-proc', 'user-err', 'werror-ok', 'ap-err', 'gen-err'\n",
        ),
        ("ok-proc/build.gradle", "plugins { id 'java' }\n"),
        ("ok-proc/src/main/java/proc/OkProcessor.java", ok_processor),
        (
            "ok-proc/src/main/resources/META-INF/services/javax.annotation.processing.Processor",
            "proc.OkProcessor\n",
        ),
        ("bad-proc/build.gradle", "plugins { id 'java' }\n"),
        (
            "bad-proc/src/main/java/proc/BadProcessor.java",
            bad_processor,
        ),
        (
            "bad-proc/src/main/resources/META-INF/services/javax.annotation.processing.Processor",
            "proc.BadProcessor\n",
        ),
        (
            "user-err/build.gradle",
            "plugins { id 'java' }\n\
             dependencies { annotationProcessor project(':ok-proc') }\n",
        ),
        (
            "user-err/src/main/java/p/App.java",
            "package p;\npublic class App { int broken = \"wrong\"; }\n",
        ),
        (
            "werror-ok/build.gradle",
            "plugins { id 'java' }\n\
             dependencies { annotationProcessor project(':ok-proc') }\n\
             tasks.named('compileJava') { options.compilerArgs += ['-Xlint:rawtypes', '-Werror'] }\n",
        ),
        (
            "werror-ok/src/main/java/p/Warn.java",
            "package p;\nimport java.util.List;\npublic class Warn { List raw; }\n",
        ),
        (
            "ap-err/build.gradle",
            "plugins { id 'java' }\n\
             dependencies { annotationProcessor project(':bad-proc') }\n",
        ),
        (
            "ap-err/src/main/java/p/Valid.java",
            "package p;\npublic class Valid {}\n",
        ),
        ("gen-err/build.gradle", gen_build),
        (
            "gen-err/src/main/java/p/Valid.java",
            "package p;\npublic class Valid {}\n",
        ),
    ]) else {
        return;
    };

    let main_gen_incomplete = |module_id: &str| {
        config
            .modules
            .iter()
            .find(|m| m.id == module_id)
            .unwrap_or_else(|| panic!("missing module {module_id}"))
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .unwrap_or_else(|| panic!("missing main compilation in {module_id}"))
            .generated_sources_incomplete
    };

    assert!(
        !main_gen_incomplete(":user-err"),
        "a compile task failing on user Java sources must not mark :user-err incomplete; failed_builds={:?}",
        config.failed_builds
    );
    assert!(
        !main_gen_incomplete(":werror-ok"),
        "a -Werror failure with a working processor must not mark :werror-ok incomplete; failed_builds={:?}",
        config.failed_builds
    );
    assert!(
        main_gen_incomplete(":ap-err"),
        "a compile task whose annotation processor throws must mark :ap-err incomplete"
    );
    assert!(
        main_gen_incomplete(":gen-err"),
        "a real generator task that fails must mark :gen-err incomplete"
    );
    let report = report(&config, ".");
    assert!(
        !report.contains(":user-err"),
        "root failure report must not blame :user-err for a user compile error: {report}"
    );
    assert!(
        !report.contains(":werror-ok"),
        "root failure report must not blame :werror-ok for a -Werror failure: {report}"
    );
}

/// Real Gradle sync covering located `Messager` errors and blocked processor
/// compiles:
/// - `:messager-err` has an annotation processor that reports an error located
///   on an element via `Messager.printMessage(ERROR, msg, elem)`; its `main`
///   compilation must be marked `generated_sources_incomplete`.
/// - `:broken-proc` has a user Java compile error and `:blocked-app` depends on
///   it via `annotationProcessor project(':broken-proc')`; `:broken-proc` must
///   stay complete while `:blocked-app` must be marked
///   `generated_sources_incomplete`.
#[test]
fn located_messager_error_and_blocked_processor_mark_incomplete() {
    let messager_processor = r#"package proc;
import java.util.Set;
import javax.annotation.processing.AbstractProcessor;
import javax.annotation.processing.RoundEnvironment;
import javax.annotation.processing.SupportedAnnotationTypes;
import javax.annotation.processing.SupportedSourceVersion;
import javax.lang.model.SourceVersion;
import javax.lang.model.element.Element;
import javax.lang.model.element.TypeElement;
import javax.tools.Diagnostic;

@SupportedAnnotationTypes("*")
@SupportedSourceVersion(SourceVersion.RELEASE_17)
public class MessagerProcessor extends AbstractProcessor {
    @Override
    public boolean process(Set<? extends TypeElement> annotations, RoundEnvironment roundEnv) {
        for (Element e : roundEnv.getRootElements()) {
            processingEnv.getMessager().printMessage(
                Diagnostic.Kind.ERROR, "[Dagger/MissingBinding] missing Foo", e);
        }
        return false;
    }
}
"#;
    let Some((_tmp, _root, config)) = sync_build(&[
        (
            "settings.gradle",
            "rootProject.name = 'messager-and-blocked'\n\
             include 'messager-proc', 'messager-err', 'broken-proc', 'blocked-app'\n",
        ),
        ("messager-proc/build.gradle", "plugins { id 'java' }\n"),
        (
            "messager-proc/src/main/java/proc/MessagerProcessor.java",
            messager_processor,
        ),
        (
            "messager-proc/src/main/resources/META-INF/services/javax.annotation.processing.Processor",
            "proc.MessagerProcessor\n",
        ),
        (
            "messager-err/build.gradle",
            "plugins { id 'java' }\n\
             dependencies { annotationProcessor project(':messager-proc') }\n",
        ),
        (
            "messager-err/src/main/java/p/Bad.java",
            "package p;\npublic class Bad {}\n",
        ),
        ("broken-proc/build.gradle", "plugins { id 'java' }\n"),
        (
            "broken-proc/src/main/java/proc/BrokenProc.java",
            "package proc;\npublic class BrokenProc { int broken = \"wrong\"; }\n",
        ),
        (
            "blocked-app/build.gradle",
            "plugins { id 'java' }\n\
             dependencies { annotationProcessor project(':broken-proc') }\n",
        ),
        (
            "blocked-app/src/main/java/p/App.java",
            "package p;\npublic class App {}\n",
        ),
    ]) else {
        return;
    };

    let main_gen_incomplete = |module_id: &str| {
        config
            .modules
            .iter()
            .find(|m| m.id == module_id)
            .unwrap_or_else(|| panic!("missing module {module_id}"))
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .unwrap_or_else(|| panic!("missing main compilation in {module_id}"))
            .generated_sources_incomplete
    };

    assert!(
        main_gen_incomplete(":messager-err"),
        "a compile task whose annotation processor reports a located Messager error must mark :messager-err incomplete"
    );
    assert!(
        !main_gen_incomplete(":broken-proc"),
        "a user compile error in :broken-proc must not mark :broken-proc itself incomplete; failed_builds={:?}",
        config.failed_builds
    );
    assert!(
        main_gen_incomplete(":blocked-app"),
        "a processor compile blocked by an upstream user compile error must mark :blocked-app incomplete"
    );
}

/// The consuming plugin's actual resolution strategy determines whether a
/// missing platform variant hides composite metadata.
#[test]
fn kotlin_metadata_visibility_follows_plugin_versions_and_resolution_strategy() {
    use vlie_common::KmpMetadataVisibility::{AllPlatforms, ResolvedPlatforms};
    let Some((_tmp, _root, config)) = sync_build(&[
        (
            "settings.gradle",
            "rootProject.name = 'visibility'; include 'old', 'standard', 'experimental', 'uklibs', 'strict', 'unknown'",
        ),
        (
            "build.gradle",
            r#"
            subprojects {
                def versions = [old:'2.1.21', standard:'2.2.21', experimental:'2.2.0', uklibs:'2.3.10', strict:'2.3.20', unknown:'unknown']
                if (name == 'experimental') ext['kotlin.internal.kmp.kmpResolutionStrategy'] = 'interlibraryUklibAndPSMResolution_PreferUklibs'
                if (name == 'uklibs') ext['kotlin.internal.kmp.enableUKlibs'] = 'true'
                repositories { maven { url = rootProject.file('repo'); metadataSources { gradleMetadata() } } }
                configurations { platformCompileClasspath }
                dependencies {
                    platformCompileClasspath 'fixture:metadata:1'
                    platformCompileClasspath 'fixture:platform:1'
                }
                def common = new Expando(name:'commonMain', dependsOn:[], kotlin:new Expando(srcDirs:[file('src/commonMain/kotlin')]))
                def jvm = new Expando(name:'jvmMain', dependsOn:[common], kotlin:new Expando(srcDirs:[file('src/jvmMain/kotlin')]))
                def compilation = new Expando(defaultSourceSet:jvm, allKotlinSourceSets:[common,jvm], compileDependencyConfigurationName:'platformCompileClasspath')
                def target = new Expando(platformType:'jvm', compilations:[compilation])
                extensions.add('kotlin',new Expando(kotlinPluginVersion:versions[name], targets:[target], sourceSets:[common,jvm]))
            }
        "#,
        ),
        (
            "repo/fixture/metadata/1/metadata-1.module",
            r#"{"formatVersion":"1.1","component":{"group":"fixture","module":"metadata","version":"1"},"variants":[{"name":"metadataApiElements","attributes":{"org.jetbrains.kotlin.platform.type":"common","org.gradle.usage":"kotlin-api"}}]}"#,
        ),
        (
            "repo/fixture/platform/1/platform-1.module",
            r#"{"formatVersion":"1.1","component":{"group":"fixture","module":"platform","version":"1"},"variants":[{"name":"jvmApiElements","attributes":{"org.jetbrains.kotlin.platform.type":"jvm","org.gradle.usage":"java-api"}}]}"#,
        ),
        ("old/src/commonMain/kotlin/A.kt", "class A"),
        ("standard/src/commonMain/kotlin/A.kt", "class A"),
        ("experimental/src/commonMain/kotlin/A.kt", "class A"),
        ("uklibs/src/commonMain/kotlin/A.kt", "class A"),
        ("strict/src/commonMain/kotlin/A.kt", "class A"),
        ("unknown/src/commonMain/kotlin/A.kt", "class A"),
    ]) else {
        return;
    };
    for (name, expected) in [
        (":old", Some(ResolvedPlatforms)),
        (":standard", Some(ResolvedPlatforms)),
        (":experimental", Some(AllPlatforms)),
        (":uklibs", Some(AllPlatforms)),
        (":strict", Some(AllPlatforms)),
        (":unknown", None),
    ] {
        let module = config
            .modules
            .iter()
            .find(|module| module.id == name)
            .unwrap();
        let compilation = module
            .compilations
            .iter()
            .find(|c| c.name == "commonMain")
            .unwrap();
        assert_eq!(compilation.kmp_metadata_visibility, expected, "{name}");
        let platform = module
            .compilations
            .iter()
            .find(|c| c.name == "jvmMain")
            .unwrap();
        let variants = platform.kmp_variants.as_ref().unwrap();
        assert_eq!(
            variants.get("fixture:platform").map(Vec::as_slice),
            Some(&["jvmApiElements".to_owned()][..]),
            "{name}"
        );
        assert_eq!(
            variants.contains_key("fixture:metadata"),
            !matches!(name, ":experimental" | ":uklibs"),
            "{name}"
        );
    }
}
