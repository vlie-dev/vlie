// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Model extraction and incomplete resolution reports (REQ-8721, REQ-8661,
//! REQ-1129), run by real versions of Gradle.
//!
//! The report has one line per module, so independent scenarios are the
//! subprojects of a shared build and cost one sync between them.

use std::path::{Path, PathBuf};
use std::process::Command;

use vlie_common::testing::lacks;

use super::super::config::{ClasspathItem, ProjectConfig};
use super::*;

/// Writes `files` into a new temporary build and syncs it, or `None` without
/// a `gradle` to run.
fn sync_build(files: &[(&str, &str)]) -> Option<(tempfile::TempDir, PathBuf, ProjectConfig)> {
    if lacks("gradle on PATH", which::which("gradle").is_ok()) {
        return None;
    }
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    // A temporary build is trusted for this run, so buildSrc and included
    // builds sync too.
    options = options.with_trust_policy(crate::TrustPolicy::ClientTrusted);
    let config = sync_gradle(&root, &options).unwrap();
    Some((tmp, root, config))
}

/// The only report of an incomplete model, which is for unresolved
/// dependencies of the build at `path`.
fn report<'a>(config: &'a ProjectConfig, path: &str) -> &'a str {
    assert_eq!(config.failed_builds.len(), 1, "{:?}", config.failed_builds);
    let failed = &config.failed_builds[0];
    assert_eq!(failed.path, path);
    assert!(failed.unresolved_only, "{failed:?}");
    &failed.error
}

fn has_jar(config: &ProjectConfig, jar: &Path) -> bool {
    config.jar_pool.iter().any(|a| Path::new(&a.path) == jar)
}

/// The files of the module `group:lib:version` in the repository `repo`.
fn published(group: &str, version: &str) -> [(String, String); 2] {
    let dir = format!("repo/{group}/lib/{version}/lib-{version}");
    let pom = format!(
        "<project><modelVersion>4.0.0</modelVersion><groupId>{group}</groupId>\
         <artifactId>lib</artifactId><version>{version}</version></project>"
    );
    [
        (format!("{dir}.pom"), pom),
        (format!("{dir}.jar"), String::new()),
    ]
}

/// A missing file dependency, beside an output not built yet.
const MISSING: &str = "plugins { id 'java' }\n\
             dependencies { implementation files('libs/a.jar', 'libs/gone.jar', \
             'build/libs/later.jar') }\n";

/// A failed artifact transform.
const TRANSFORM: &str = "import org.gradle.api.artifacts.transform.*\n\
             plugins { id 'java' }\n\
             abstract class Boom implements TransformAction<TransformParameters.None> {\n\
               void transform(TransformOutputs outputs) { \
             throw new GradleException('boom') }\n\
             }\n\
             def type = Attribute.of('artifactType', String)\n\
             configurations.compileClasspath.attributes.attribute(type, 'boomed')\n\
             dependencies {\n\
               registerTransform(Boom) { from.attribute(type, 'jar'); \
             to.attribute(type, 'boomed') }\n\
               implementation files('libs/a.jar')\n\
             }\n";

/// A configuration that fails as a whole.
const REFUSED: &str = "plugins { id 'java' }\n\
             configurations.compileClasspath.incoming.beforeResolve {\n\
               throw new GradleException('refused')\n\
             }\n";

/// Each source set's processor configuration.
const PROCESSORS: &str = "plugins { id 'java' }\n\
             repositories { maven { url = uri('no-repository') } }\n\
             dependencies {\n\
               annotationProcessor files('libs/gone.jar')\n\
               testAnnotationProcessor 'org.missing:p:1'\n\
             }\n";

/// A compile classpath that is not the source set's configuration.
const CUSTOM: &str = "plugins { id 'java' }\n\
             repositories { maven { url = uri('no-repository') } }\n\
             configurations { special }\n\
             dependencies { special 'org.missing:lib:1.0'\n\
               special files('libs/a.jar', 'libs/gone.jar') }\n\
             compileJava.classpath = configurations.special\n";

/// A compile argument that throws.
const ARGUMENT: &str = "plugins { id 'java' }\n\
             compileJava.options.compilerArgs.add(new Object() {\n\
               String toString() { throw new GradleException('boom') }\n\
             })\n";

/// An unresolvable annotation processor beside one that resolves.
const PROCESSOR: &str = "plugins { id 'java' }\n\
             dependencies { annotationProcessor files('libs/p.jar')\n\
             annotationProcessor 'org.missing:processor:1.0' }\n";

/// A jar written outside the build directory.
const OUTSIDE_LIB: &str = "plugins { id 'java' }\njar.destinationDirectory = file('dist')\n";

/// A consumer of `OUTSIDE_LIB` that asks for its jar.
const OUTSIDE_APP: &str = "plugins { id 'java' }\n\
             dependencies { implementation project(':outside-lib') }\n\
             configurations.compileClasspath.attributes.attribute(\
             LibraryElements.LIBRARY_ELEMENTS_ATTRIBUTE, \
             objects.named(LibraryElements, LibraryElements.JAR))\n";

/// A project without sources that lacks a dependency.
const AGGREGATOR: &str =
    "plugins { id 'java' }\ndependencies { implementation 'org.missing:lib:1.0' }\n";

/// An unresolved coordinate inside one whose transform fails.
const COORDINATE: &str = "import org.gradle.api.artifacts.transform.*\n\
             plugins { id 'java' }\n\
             abstract class Boom implements TransformAction<TransformParameters.None> {\n\
               void transform(TransformOutputs outputs) { throw new GradleException('boom') }\n\
             }\n\
             def type = Attribute.of('artifactType', String)\n\
             configurations.compileClasspath.attributes.attribute(type, 'boomed')\n\
             repositories { maven { url = uri('repo') } }\n\
             dependencies {\n\
               registerTransform(Boom) { from.attribute(type, 'jar'); to.attribute(type, 'boomed') }\n\
               implementation 'sub:lib:10', 'b:lib:1'\n\
             }\n";

/// Dependencies with and without a sources JAR.
const ATTACHMENTS: &str = "plugins { id 'java' }\n\
             repositories { maven { url = uri('repo') } }\n\
             dependencies { implementation 'with:lib:1', 'bare:lib:1', 'org.missing:lib:1.0' }\n";

/// A Kotlin Multiplatform module, which has no `java` source sets.
const KMP: &str = "configurations { jvmMainCompileClasspath }\n\
             repositories { maven { url = uri('no-repository') } }\n\
             dependencies {\n\
               jvmMainCompileClasspath 'org.missing:lib:1.0'\n\
               jvmMainCompileClasspath files('libs/a.jar', 'libs/gone.jar')\n\
             }\n\
             def main = new Expando(name: 'jvmMain', dependsOn: [],\n\
               kotlin: new Expando(srcDirs: [file('src/jvmMain/kotlin')]))\n\
             extensions.add('kotlin',\n\
               new Expando(kotlinPluginVersion: '1.9.25', sourceSets: [main]))\n";

/// A Kotlin Multiplatform module exercising a non-archive Kotlin/Native
/// binary task, a throwing lazy provider inside `compileTask.libraries`,
/// a throwing `compileTask.libraries` provider getter, a fallback
/// `commonTestDependenciesMetadata` configuration, generated KSP roots,
/// and an unresolvable `commonMain` source set.
const KMP_NATIVE_AND_LAZY: &str = "configurations {\n\
               jvmMainCompileClasspath\n\
               iosArm64MainCompileClasspath\n\
               jsMainCompileClasspath\n\
               commonTestResolvableDependenciesMetadata { canBeResolved = false }\n\
               commonTestDependenciesMetadata\n\
             }\n\
             dependencies {\n\
               iosArm64MainCompileClasspath files('build/classes/jvm')\n\
               commonTestDependenciesMetadata files('libs/meta.jar')\n\
             }\n\
             def iosBin = tasks.register('iosArm64Binaries') { }\n\
             def lazyLibs = objects.fileCollection().from('libs/ok.jar', ({ throw new org.gradle.api.InvalidUserCodeException('commonizeNativeDistribution not run') } as java.util.concurrent.Callable))\n\
             def jvmTask = tasks.register('compileKotlinJvm') {\n\
               ext.libraries = lazyLibs\n\
             }\n\
             def jsTask = tasks.register('compileKotlinJs') {\n\
               ext.libraries = providers.provider { throw new org.gradle.api.InvalidUserCodeException('js libraries getter failed') }\n\
             }\n\
             def commonMain = new Expando(name: 'commonMain', dependsOn: [],\n\
               kotlin: new Expando(srcDirs: [file('src/commonMain/kotlin')]))\n\
             def commonTest = new Expando(name: 'commonTest', dependsOn: [commonMain],\n\
               kotlin: new Expando(srcDirs: [file('src/commonTest/kotlin')]))\n\
             def jvmMain = new Expando(name: 'jvmMain', dependsOn: [commonMain],\n\
               kotlin: new Expando(srcDirs: [file('src/jvmMain/kotlin')]))\n\
             def iosMain = new Expando(name: 'iosArm64Main', dependsOn: [commonMain],\n\
               kotlin: new Expando(srcDirs: [file('src/iosArm64Main/kotlin')]))\n\
             def jsMain = new Expando(name: 'jsMain', dependsOn: [commonMain],\n\
               kotlin: new Expando(srcDirs: [file('src/jsMain/kotlin')]))\n\
             def jvmComp = new Expando(name: 'main', defaultSourceSet: jvmMain,\n\
               compileDependencyConfigurationName: 'jvmMainCompileClasspath',\n\
               allKotlinSourceSets: [jvmMain, commonMain],\n\
               compileTaskProvider: jvmTask,\n\
               output: new Expando(classesDirs: files('build/classes/jvm')))\n\
             def iosComp = new Expando(name: 'main', defaultSourceSet: iosMain,\n\
               compileDependencyConfigurationName: 'iosArm64MainCompileClasspath',\n\
               allKotlinSourceSets: [iosMain, commonMain],\n\
               compileTaskProvider: null,\n\
               output: new Expando(classesDirs: files()))\n\
             def jsComp = new Expando(name: 'main', defaultSourceSet: jsMain,\n\
               compileDependencyConfigurationName: 'jsMainCompileClasspath',\n\
               allKotlinSourceSets: [jsMain, commonMain],\n\
               compileTaskProvider: jsTask,\n\
               output: new Expando(classesDirs: files()))\n\
             def jvmTarget = new Expando(platformType: 'jvm', artifactsTaskName: null,\n\
               compilations: [jvmComp])\n\
             def iosTarget = new Expando(platformType: 'native', artifactsTaskName: iosBin.name,\n\
               compilations: [iosComp])\n\
             def jsTarget = new Expando(platformType: 'js', artifactsTaskName: null,\n\
               compilations: [jsComp])\n\
             extensions.add('kotlin', new Expando(\n\
               kotlinPluginVersion: '2.1.0',\n\
               targets: [jvmTarget, iosTarget, jsTarget],\n\
               sourceSets: [commonMain, commonTest, jvmMain, iosMain, jsMain]))\n";

/// An Android module missing files of a compile task and of the fallback.
const ANDROID: &str = "def set = { n -> new Expando(name: n,\n\
               java: new Expando(srcDirs: [file(\"src/$n/java\")])) }\n\
             extensions.add('android',\n\
               new Expando(sourceSets: [set('main'), set('test')], bootClasspath: []))\n\
             configurations { debugUnitTestCompileClasspath }\n\
             dependencies { debugUnitTestCompileClasspath files('libs/fallback-gone.jar') }\n\
             tasks.register('compileDebugJavaWithJavac') {\n\
               ext.classpath = files('libs/task-gone.jar')\n\
             }\n";

/// An Android variant not named `debug` whose classpaths throw.
const FLAVORED: &str = "def set = { n -> new Expando(name: n,\n\
               java: new Expando(srcDirs: [file(\"src/$n/java\")])) }\n\
             def broken = new Expando(get: { throw new GradleException('unresolved') })\n\
             def variant = new Expando(name: 'freeDebug', javaCompileProvider: broken,\n\
               unitTestVariant: new Expando(javaCompileProvider: broken))\n\
             class Android { List sourceSets; List applicationVariants; List bootClasspath = [] }\n\
             extensions.add('android', new Android(sourceSets: [set('main'), set('test')],\n\
               applicationVariants: [variant]))\n\
             repositories { maven { url = uri('no-repository') } }\n\
             configurations { freeDebugCompileClasspath }\n\
             dependencies { freeDebugCompileClasspath 'org.missing:lib:1.0' }\n";

/// A compiler plugin and a source set that fail.
const KOTLIN_FAILURES: &str = "configurations { kotlinCompilerPluginClasspathJvmMain }\n\
             repositories { maven { url = uri('no-repository') } }\n\
             dependencies { kotlinCompilerPluginClasspathJvmMain 'org.missing:plugin:1.0' }\n\
             def main = new Expando(name: 'jvmMain', dependsOn: [],\n\
               kotlin: new Expando(srcDirs: [file('src/jvmMain/kotlin')]))\n\
             class Broken { String getName() { 'jvmTest' }\n\
               Object getKotlin() { throw new IllegalStateException('boom') } }\n\
             extensions.add('kotlin', new Expando(kotlinPluginVersion: '1.9.25',\n\
               sourceSets: [main, new Broken()]))\n";

const SOURCE: &str = "package p; class A {}\n";
const TEST_SOURCE: &str = "package p; class ATest {}\n";

/// A subproject of a shared build: its name, build script and other files.
type Module<'a> = (&'a str, String, Vec<(String, String)>);

fn module<'a>(name: &'a str, build: &str, files: &[(&str, &str)]) -> Module<'a> {
    let files = files
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect();
    (name, build.to_string(), files)
}

/// Syncs one build of `modules`.
fn sync_modules(modules: &[Module<'_>]) -> Option<(tempfile::TempDir, PathBuf, ProjectConfig)> {
    let mut settings = "rootProject.name = 'p'\n".to_string();
    let mut files = Vec::new();
    for (name, build, own) in modules {
        settings.push_str(&format!("include '{name}'\n"));
        files.push((format!("{name}/build.gradle"), build.clone()));
        for (path, text) in own {
            files.push((format!("{name}/{path}"), text.clone()));
        }
    }
    files.push(("settings.gradle".to_string(), settings));
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    sync_build(&files)
}

/// The report's line for the module `id`, when it has one.
fn line_of<'a>(report: &'a str, id: &str) -> Option<&'a str> {
    let start = format!("module {id}: ");
    report.lines().find(|line| line.starts_with(&start))
}

fn line<'a>(report: &'a str, id: &str) -> &'a str {
    line_of(report, id).unwrap_or_else(|| panic!("no line for {id}: {report}"))
}

/// The archive names of the classpath of the `main` compilation of the module
/// `id`, empty when it takes the module's resolved dependencies.
fn classpath_names(config: &ProjectConfig, id: &str) -> Vec<String> {
    let module = config.modules.iter().find(|m| m.id == id).unwrap();
    let compilation = module
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .unwrap();
    compilation
        .classpath
        .iter()
        .filter_map(|item| match item {
            ClasspathItem::Archive { index } => {
                Path::new(&config.jar_pool[*index].path).file_name()
            }
            ClasspathItem::Compilation { .. } => None,
        })
        .map(|name| name.to_string_lossy().into_owned())
        .collect()
}

/// A Java build with one unresolvable module and `classpath` as its compile
/// classpath.
fn classpath_module<'a>(name: &'a str, classpath: &str) -> Module<'a> {
    let build = format!(
        "plugins {{ id 'java' }}\n\
         repositories {{ maven {{ url = uri('no-repository') }} }}\n\
         dependencies {{ implementation 'org.missing:lib:1.0'\n\
           implementation files('libs/a.jar', 'libs/drop.jar') }}\n\
         compileJava.classpath = {classpath}\n",
    );
    module(
        name,
        &build,
        &[
            ("libs/a.jar", ""),
            ("libs/drop.jar", ""),
            ("libs/x.jar", ""),
            ("src/main/java/p/A.java", SOURCE),
        ],
    )
}

/// Each filtered, subtracted or callable classpath, and the archives that stay.
const WRAPPED: [(&str, &str, &[&str]); 4] = [
    (
        "wrapped-filter",
        "configurations.compileClasspath.filter { it.name != 'drop.jar' } \
             + files('libs/x.jar')",
        &["a.jar", "x.jar"],
    ),
    (
        "wrapped-minus",
        "configurations.compileClasspath.minus(files('libs/drop.jar'))",
        &["a.jar"],
    ),
    (
        "wrapped-nested",
        "files('libs/x.jar') + configurations.compileClasspath\
             .minus(files('libs/drop.jar')).filter { true }",
        &["x.jar", "a.jar"],
    ),
    (
        "wrapped-callable",
        "files({ configurations.compileClasspath }, 'libs/x.jar')",
        &["a.jar", "drop.jar", "x.jar"],
    ),
];

/// What each Java module loses is one line of the report, and what nothing
/// compiles against or a sibling has yet to build is none.
#[test]
fn java_modules_report_what_they_lack() {
    let [sub_pom, sub_jar] = published("sub", "10");
    let [with_pom, with_jar] = published("with", "1");
    let [bare_pom, bare_jar] = published("bare", "1");
    let sources = "repo/with/lib/1/lib-1-sources.jar";
    let main = ("src/main/java/p/A.java", SOURCE);
    let test = ("src/test/java/p/ATest.java", TEST_SOURCE);
    let mut modules = vec![
        module("healthy", "plugins { id 'java' }\n", &[main]),
        module("missing", MISSING, &[("libs/a.jar", ""), main]),
        module("transform", TRANSFORM, &[("libs/a.jar", ""), main]),
        module("refused", REFUSED, &[main]),
        module("processor", PROCESSOR, &[("libs/p.jar", ""), main]),
        module("processors", PROCESSORS, &[main, test]),
        module("custom", CUSTOM, &[("libs/a.jar", ""), main]),
        module("argument", ARGUMENT, &[main]),
        module(
            "outside-lib",
            OUTSIDE_LIB,
            &[("src/main/java/q/B.java", "package q; public class B {}\n")],
        ),
        module("outside-app", OUTSIDE_APP, &[main]),
        module("aggregator", AGGREGATOR, &[]),
        module(
            "coordinate",
            COORDINATE,
            &[(&sub_pom.0, &sub_pom.1), (&sub_jar.0, &sub_jar.1), main],
        ),
        module(
            "attachments",
            ATTACHMENTS,
            &[
                (&with_pom.0, &with_pom.1),
                (&with_jar.0, &with_jar.1),
                (sources, ""),
                (&bare_pom.0, &bare_pom.1),
                (&bare_jar.0, &bare_jar.1),
                main,
            ],
        ),
        classpath_module(
            "unreadable",
            "files({ configurations.compileClasspath.files }, 'libs/x.jar')",
        ),
    ];
    for (name, classpath, _) in WRAPPED {
        modules.push(classpath_module(name, classpath));
    }
    let Some((_tmp, root, config)) = sync_modules(&modules) else {
        return;
    };
    let report = report(&config, ".");
    for complete in ["healthy", "outside-lib", "outside-app", "aggregator"] {
        assert_eq!(line_of(report, &format!(":{complete}")), None, "{report}");
    }
    assert_eq!(report.lines().count(), modules.len() - 4, "{report}");
    assert_missing_and_failed(&config, &root, report);
    assert_processors(&config, &root, report);
    assert_classpaths(&config, &root, report);

    let coordinate = line(report, ":coordinate");
    assert!(coordinate.contains("b:lib:1 (main"), "{coordinate}");
    assert!(coordinate.contains("sub:lib:10"), "{coordinate}");

    // A dependency without a sources JAR, or one that doesn't resolve, leaves
    // the others their source attachments.
    let attached = config.jar_pool.iter().find(|a| a.id == "with:lib:1");
    assert_eq!(
        attached.and_then(|a| a.source_path.as_deref().map(Path::new)),
        Some(root.join("attachments").join(sources).as_path()),
        "{:?}",
        config.jar_pool
    );

    let comp_incomplete = |id: &str, name: &str| {
        config
            .modules
            .iter()
            .find(|m| m.id == id)
            .unwrap()
            .compilations
            .iter()
            .find(|c| c.name == name)
            .unwrap()
            .classpath_incomplete
    };
    assert!(!comp_incomplete(":healthy", "main"));
    assert!(comp_incomplete(":missing", "main"));
    assert!(comp_incomplete(":processors", "main"));
    assert!(comp_incomplete(":processors", "test"));
}

fn assert_missing_and_failed(config: &ProjectConfig, root: &Path, report: &str) {
    // A missing file is reported, and an output not built yet is not.
    let missing = line(report, ":missing");
    let gone = root.join("missing/libs/gone.jar");
    assert!(
        missing.starts_with("module :missing: 1 unresolved or skipped dependency: "),
        "{missing}"
    );
    assert!(
        missing.contains(&format!("missing file {}", gone.display())),
        "{missing}"
    );
    assert!(!missing.contains("later.jar"), "{missing}");
    assert!(has_jar(config, &root.join("missing/libs/a.jar")));

    let transform = line(report, ":transform");
    assert!(transform.contains("a.jar"), "{transform}");
    assert!(transform.contains("(main"), "{transform}");

    // However many Gradle APIs hit it, a failed configuration is one entry.
    let refused = line(report, ":refused");
    assert!(
        refused.starts_with("module :refused: 1 unresolved or skipped dependency: "),
        "{refused}"
    );
    assert!(
        refused.contains("compileClasspath resolution (main"),
        "{refused}"
    );

    let argument = line(report, ":argument");
    assert!(
        argument.contains("compileJava resolution (main"),
        "{argument}"
    );
}

fn assert_processors(config: &ProjectConfig, root: &Path, report: &str) {
    // An unresolvable processor costs its module that processor only.
    let processor = line(report, ":processor");
    assert!(
        processor.starts_with("module :processor: 1 "),
        "{processor}"
    );
    assert!(
        processor.contains("org.missing:processor:1.0 (annotationProcessor"),
        "{processor}"
    );
    let module = config
        .modules
        .iter()
        .find(|m| m.id == ":processor")
        .unwrap();
    let args = module.compilations[0].java_compiler_args.as_ref().unwrap();
    let jar = root.join("processor/libs/p.jar");
    assert!(
        args.iter().any(|a| Path::new(a) == jar),
        "the processor path lost p.jar: {args:?}"
    );

    let processors = line(report, ":processors");
    assert!(
        processors.contains("org.missing:p:1 (testAnnotationProcessor"),
        "{processors}"
    );
    assert!(
        processors.contains("gone.jar (annotationProcessor"),
        "{processors}"
    );
}

fn assert_classpaths(config: &ProjectConfig, root: &Path, report: &str) {
    // A replaced classpath reports what it lacks and keeps what it has.
    let custom = line(report, ":custom");
    assert!(custom.contains("org.missing:lib:1.0 (main"), "{custom}");
    assert!(custom.contains("gone.jar (main"), "{custom}");
    assert!(has_jar(config, &root.join("custom/libs/a.jar")), "{custom}");

    // A wrapped part keeps what resolves under it.
    for (name, classpath, expected) in WRAPPED {
        let id = format!(":{name}");
        let wrapped = line(report, &id);
        assert!(wrapped.contains("org.missing:lib:1.0 (main"), "{wrapped}");
        assert!(!wrapped.contains("unreadable"), "{wrapped}");
        assert_eq!(classpath_names(config, &id), expected, "{classpath}");
    }

    // A part that can't be read is named, and the compilation takes the
    // module's resolved dependencies in place of what is left of it.
    let unreadable = line(report, ":unreadable");
    assert!(
        unreadable.contains("unreadable classpath part "),
        "{unreadable}"
    );
    assert!(classpath_names(config, ":unreadable").is_empty());
    assert!(
        has_jar(config, &root.join("unreadable/libs/a.jar")),
        "{unreadable}"
    );
}

/// Kotlin Multiplatform and Android modules report what they lack.
#[test]
fn kotlin_and_android_modules_report_what_they_lack() {
    let main = ("src/main/java/p/A.java", SOURCE);
    let test = ("src/test/java/p/ATest.java", TEST_SOURCE);
    let kotlin = ("src/jvmMain/kotlin/A.kt", "class A\n");
    let Some((_tmp, root, config)) = sync_modules(&[
        module("kmp", KMP, &[("libs/a.jar", ""), kotlin]),
        module(
            "kmp-native-and-lazy",
            KMP_NATIVE_AND_LAZY,
            &[
                ("libs/ok.jar", ""),
                ("libs/meta.jar", ""),
                ("src/commonMain/kotlin/C.kt", "class C\n"),
                ("src/commonTest/kotlin/CTest.kt", "class CTest\n"),
                ("src/jvmMain/kotlin/J.kt", "class J\n"),
                ("src/iosArm64Main/kotlin/N.kt", "class N\n"),
                ("src/jsMain/kotlin/W.kt", "class W\n"),
                (
                    "build/generated/ksp/jvm/jvmMain/kotlin/Gen.kt",
                    "class Gen\n",
                ),
            ],
        ),
        module("android", ANDROID, &[main, test]),
        module("flavored", FLAVORED, &[main, test]),
        module("plugin", KOTLIN_FAILURES, &[kotlin]),
    ]) else {
        return;
    };
    let report = report(&config, ".");

    let kmp = line(report, ":kmp");
    assert!(kmp.contains("org.missing:lib:1.0 (jvmMain"), "{kmp}");
    assert!(kmp.contains("gone.jar (jvmMain)"), "{kmp}");
    assert!(has_jar(&config, &root.join("kmp/libs/a.jar")), "{kmp}");
    let kmp_mod = config.modules.iter().find(|m| m.id == ":kmp").unwrap();
    assert!(kmp_mod.compilations[0].classpath_incomplete);

    let native_line = line(report, ":kmp-native-and-lazy");
    assert!(
        !native_line.contains("Kotlin target resolution"),
        "non-archive native binaries task must not record a target failure: {native_line}"
    );
    assert!(
        native_line.contains("unreadable classpath part ") && native_line.contains("(jvmMain"),
        "{native_line}"
    );
    assert!(
        native_line.contains("jsMain libraries resolution (jsMain"),
        "throwing libraries provider getter must be recorded in resolution failures: {native_line}"
    );
    assert!(
        native_line.contains("metadata classpath unavailable (commonMain)"),
        "unresolvable common source set must be recorded in resolution failures: {native_line}"
    );
    let native_mod = config
        .modules
        .iter()
        .find(|m| m.id == ":kmp-native-and-lazy")
        .unwrap();
    let comp = |name: &str| {
        native_mod
            .compilations
            .iter()
            .find(|c| c.name == name)
            .unwrap()
    };
    assert_eq!(
        comp("commonMain").kmp_metadata_visibility,
        Some(vlie_common::KmpMetadataVisibility::ResolvedPlatforms)
    );
    let jvm = comp("jvmMain");
    assert!(jvm.kmp_default_source_set);
    assert!(jvm.kmp_variants.is_some());
    assert!(jvm.classpath_incomplete);
    let jvm_archives = native_mod.compilation_archives(&config, jvm);
    assert!(
        jvm_archives.contains(&root.join("kmp-native-and-lazy/libs/ok.jar")),
        "resolved part of lazy libraries must reach jvmMain's compilation classpath: {jvm_archives:?}"
    );
    assert!(
        jvm.source_roots
            .iter()
            .any(|r| r.ends_with("build/generated/ksp/jvm/jvmMain/kotlin")),
        "generated KSP roots must survive throwing libraries resolution: {:?}",
        jvm.source_roots
    );
    let js = comp("jsMain");
    assert!(js.kmp_default_source_set);
    assert!(js.kmp_variants.is_some());
    assert!(
        js.classpath_incomplete,
        "throwing libraries provider getter must mark jsMain classpath_incomplete"
    );
    let ios = comp("iosArm64Main");
    assert!(ios.kmp_default_source_set);
    assert!(
        !ios.classpath_incomplete,
        "healthy sibling compilation must not inherit another compilation's library failure"
    );
    assert!(
        ios.depends_on.iter().any(|dep| dep == "jvmMain"),
        "intra-module compilation output should record a local depends_on edge: {:?}",
        ios.depends_on
    );
    let common_test = comp("commonTest");
    assert!(!common_test.classpath_incomplete);
    let common_test_archives = native_mod.compilation_archives(&config, common_test);
    assert!(
        common_test_archives.contains(&root.join("kmp-native-and-lazy/libs/meta.jar")),
        "fallback metadata jar must reach commonTest's compilation classpath: {common_test_archives:?}"
    );
    assert!(comp("commonMain").classpath_incomplete);

    let android = line(report, ":android");
    assert!(android.contains("task-gone.jar (main)"), "{android}");
    assert!(android.contains("fallback-gone.jar (test)"), "{android}");

    // A flavored variant's classpath is read from its own configurations, and
    // is reported when none of them exists.
    let flavored = line(report, ":flavored");
    assert!(flavored.contains("org.missing:lib:1.0 (main"), "{flavored}");
    assert!(
        flavored.contains("test classpath resolution (test"),
        "{flavored}"
    );

    let plugin = line(report, ":plugin");
    assert!(
        plugin.contains("org.missing:plugin:1.0 (jvmMain"),
        "{plugin}"
    );
    assert!(
        plugin.contains("Kotlin source set resolution (jvmTest"),
        "{plugin}"
    );
}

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

/// Resource-only and empty modules skip resolution unless another module needs them.
#[test]
fn source_less_modules_skip_classpath_and_sources_resolution() {
    let build = r#"
        plugins { id 'java' }
        repositories { maven { url = uri('repo') } }
        dependencies { implementation "${project.name}:lib:1" }
        configurations.compileClasspath.incoming.beforeResolve {
            file('resolved').text = 'yes'
        }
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
        assert_eq!(root.join(name).join("resolved").is_file(), needed, "{name}");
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
    std::fs::remove_file(root.join("producer/resolved")).unwrap();
    let mut options = SyncOptions::new(root.clone());
    options.offline = true;
    let updated = sync_gradle(
        &root,
        &options.with_trust_policy(crate::TrustPolicy::ClientTrusted),
    )
    .unwrap();
    assert!(root.join("empty/resolved").is_file());
    assert!(!root.join("producer/resolved").exists());
    assert!(
        updated
            .jar_pool
            .iter()
            .any(|a| a.id == "empty:lib:1" && a.source_path.is_some())
    );
    assert!(!updated.jar_pool.iter().any(|a| a.id == "producer:lib:1"));
}
