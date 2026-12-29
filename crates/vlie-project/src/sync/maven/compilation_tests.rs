// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::toolchain::JarArtifact;
use super::*;

/// The project's POM. It pins the build and model plugins, so an offline
/// Maven run resolves their versions from the project, and it runs no
/// resources goal, since there are no resources to copy. `cargo xtask
/// maven-test-repository` downloads the plugins it names.
const POM: &str = include_str!("../../../tests/fixtures/maven-processor/pom.xml");

/// A project that a Maven sync compiled with the capture plugin.
struct CapturedBuild {
    workspace: tempfile::TempDir,
    config: ProjectConfig,
    captured: crate::sync::capture::CapturedModel,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GeneratedClass {
    Malformed,
    Valid,
}

/// Why a sync of these tests failed.
#[derive(Debug)]
struct Unbuilt {
    /// Whether an offline sync stopped at an artifact that the local Maven
    /// repository lacks.
    lacks_an_artifact: bool,
    /// What the sync reported.
    report: String,
}

/// Syncs the project of [`write_processor_project`] once, offline, so no
/// repository's answer or speed reaches the result.
///
/// The local Maven repository must hold the build's plugins, which `cargo
/// xtask maven-test-repository` downloads before the tests run. Without
/// them this is `None` off CI and a failure on CI, as for any prerequisite.
fn captured_build(java_home: &Path, generated: GeneratedClass) -> Option<CapturedBuild> {
    match sync_processor_project(java_home, true, generated) {
        Ok(build) => Some(build),
        Err(failure) if failure.lacks_an_artifact => {
            let what = format!(
                "Maven plugins of the test build (run `mise run maven-test-repository`): {}",
                failure.report
            );
            vlie_common::testing::lacks(&what, false);
            None
        }
        Err(failure) => panic!("{}", failure.report),
    }
}

/// Syncs a new copy of the project of [`write_processor_project`], and
/// fails when the sync does or when its compile captured nothing.
fn sync_processor_project(
    java_home: &Path,
    offline: bool,
    generated: GeneratedClass,
) -> Result<CapturedBuild, Unbuilt> {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    write_processor_project(&root, java_home, generated);
    captured_sync(tmp, java_home, offline)
}

/// Syncs the project in `workspace` with capture on, and reads what its
/// compile captured.
fn captured_sync(
    workspace: tempfile::TempDir,
    java_home: &Path,
    offline: bool,
) -> Result<CapturedBuild, Unbuilt> {
    let root = workspace.path().canonicalize().unwrap();
    let config = sync_in(&root, java_home, crate::sync::CaptureMode::Enabled, offline)?;
    let captured = crate::sync::capture::load_captured(&root)
        .filter(|captured| !captured.compilations.is_empty() || !captured.off.is_empty())
        .ok_or_else(|| Unbuilt {
            lacks_an_artifact: false,
            report: format!("no compile was captured: {:?}", config.failed_builds),
        })?;
    Ok(CapturedBuild {
        workspace,
        config,
        captured,
    })
}

/// Writes a Maven project whose annotation processor warns on `App` and
/// generates a class file, either valid or malformed for the diagnostic test.
pub(super) fn write_processor_project(root: &Path, java_home: &Path, generated: GeneratedClass) {
    let write = |p: &str, text: &str| {
        let path = root.join(p);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    // Each Maven invocation is a short-lived JVM compiling a tiny fixture.
    // Avoid competing with parallel build fixtures for compiler and GC threads,
    // and avoid optimizing methods that will never run long enough to benefit.
    write(
        ".mvn/jvm.config",
        "-Xms64m\n-Xmx512m\n-XX:ActiveProcessorCount=1\n-XX:+UseSerialGC\n-XX:TieredStopAtLevel=1\n",
    );
    // The single-repository fixture needs no remote repository prefix index.
    // Maven Resolver otherwise parses its large auto-discovered index on every
    // invocation, even for an offline build with no project dependencies.
    write(
        ".mvn/maven.config",
        "-Daether.remoteRepositoryFilter.prefixes=false\n",
    );
    // The processor warns on each root element and, in its first round,
    // writes `Gen.class`: an interface of version 51.0 with a default
    // method, which javac's `ClassReader` rejects.
    let processor = "package proc;\n\
         import java.io.*;\n\
         import java.util.Set;\n\
         import javax.annotation.processing.*;\n\
         import javax.lang.model.SourceVersion;\n\
         import javax.lang.model.element.*;\n\
         @SupportedAnnotationTypes(\"*\")\n\
         public class Gen extends AbstractProcessor {\n\
         \x20   private boolean done;\n\
         \x20   public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {\n\
         \x20       if (done || env.processingOver()) return false;\n\
         \x20       done = true;\n\
         \x20       for (Element e : env.getRootElements()) {\n\
         \x20           processingEnv.getMessager()\
             .printWarning(\"look at \" + e.getSimpleName(), e);\n\
         \x20       }\n\
         \x20       try (DataOutputStream out = new DataOutputStream(\n\
         \x20               processingEnv.getFiler()\
             .createClassFile(\"Gen\").openOutputStream())) {\n\
         \x20           out.writeInt(0xCAFEBABE); out.writeShort(0); out.writeShort(51);\n\
         \x20           out.writeShort(7);\n\
         \x20           out.writeByte(1); out.writeUTF(\"Gen\");\n\
         \x20           out.writeByte(7); out.writeShort(1);\n\
         \x20           out.writeByte(1); out.writeUTF(\"java/lang/Object\");\n\
         \x20           out.writeByte(7); out.writeShort(3);\n\
         \x20           out.writeByte(1); out.writeUTF(\"test\");\n\
         \x20           out.writeByte(1); out.writeUTF(\"()V\");\n\
         \x20           out.writeShort(0x0601); out.writeShort(2); out.writeShort(4);\n\
         \x20           out.writeShort(0); out.writeShort(0); out.writeShort(1);\n\
         \x20           out.writeShort(0x0001); out.writeShort(5); \
             out.writeShort(6); out.writeShort(0);\n\
         \x20           out.writeShort(0);\n\
         \x20       } catch (IOException ex) {\n\
         \x20           throw new UncheckedIOException(ex);\n\
         \x20       }\n\
         \x20       return false;\n\
         \x20   }\n\
         \x20   public SourceVersion getSupportedSourceVersion() { return \
             SourceVersion.latest(); }\n\
         }\n";
    // The successful variant emits a legal abstract interface method instead
    // of a malformed default method. The diagnostic fixture still emits the
    // malformed class and tests the compiler's error.
    let processor = if generated == GeneratedClass::Valid {
        processor.replace("out.writeShort(0x0001)", "out.writeShort(0x0401)")
    } else {
        processor.to_owned()
    };
    write("proc-src/proc/Gen.java", &processor);
    let classes = root.join("proc-classes");
    let built = Command::new(java_home.join("bin").join("javac"))
        .arg("-d")
        .arg(&classes)
        .arg(root.join("proc-src/proc/Gen.java"))
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    let pom = if generated == GeneratedClass::Valid {
        // A successful main and test compile leave genuine compile records.
        // The test source needs no processor, since the main compile already
        // generated its class and warning.
        write(
            "src/test/java/app/AppTest.java",
            "package app; class AppTest {}\n",
        );
        POM.replace(
            "</compilerArgs></configuration>",
            "</compilerArgs></configuration><executions><execution><id>default-testCompile</id><configuration><proc>none</proc></configuration></execution></executions>",
        )
    } else {
        POM.to_owned()
    };
    write("pom.xml", &pom);
    write(
        "src/main/java/app/App.java",
        "package app;\n\nclass App {}\n",
    );
}

/// a Maven sync compiles with the capture plugin, so
/// a processor's `Messager` warning reaches `.vlie/captured.json` with
/// its file, position and processor, and the class file the processor
/// generated is recorded as one javac reads in its next round.
#[test]
fn a_maven_compile_captures_a_processors_warning_and_generated_class() {
    if vlie_common::testing::lacks("mvn on PATH", which::which("mvn").is_ok()) {
        return;
    }
    let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let Some(CapturedBuild {
        config, captured, ..
    }) = captured_build(&java_home, GeneratedClass::Malformed)
    else {
        return;
    };

    assert!(captured.off.is_empty(), "{:?}", captured.off);
    let module = &config.modules[0];
    let compilation = captured
        .compilations
        .iter()
        .find(|c| c.module.as_deref() == Some(module.id.as_str()))
        .unwrap_or_else(|| panic!("no compilation of {:?}: {captured:?}", module.id));
    let warning = compilation
        .diagnostics
        .iter()
        .find(|d| d.key == "compiler.warn.proc.messager")
        .expect("no proc.messager");
    assert_eq!(warning.message, "look at App");
    assert_eq!(warning.processor.as_deref(), Some("proc.Gen"));
    assert!(
        warning
            .file
            .as_deref()
            .unwrap()
            .ends_with("src/main/java/app/App.java")
    );
    assert_eq!((warning.line, warning.column), (3, 1));
    let generated = compilation
        .generated
        .iter()
        .find(|g| g.name == "Gen")
        .unwrap_or_else(|| panic!("no generated Gen: {compilation:?}"));
    assert!(generated.file.ends_with("target/classes/Gen.class"));
    assert!(
        compilation
            .diagnostics
            .iter()
            .any(|d| d.key == "compiler.err.cant.access")
    );
}

/// A repository without the build's plugins ends the offline sync as a
/// missing artifact, which [`captured_build`] takes for a missing
/// prerequisite.
#[test]
fn an_offline_sync_names_a_repository_without_the_plugins() {
    if vlie_common::testing::lacks("mvn on PATH", which::which("mvn").is_ok()) {
        return;
    }
    let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let tmp = tempfile::TempDir::new().unwrap();
    let repository = tempfile::TempDir::new().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    write_processor_project(&root, &java_home, GeneratedClass::Valid);
    // A build setting reaches Maven after any repository the sync picks
    // itself, so it wins under a read-only home too.
    std::fs::write(
        root.join(".vlie.toml"),
        format!(
            "[sync.maven.properties]\n\"maven.repo.local\" = '{}'\n",
            repository.path().display()
        ),
    )
    .unwrap();

    let failure = captured_sync(tmp, &java_home, true)
        .err()
        .expect("an empty repository holds no plugin");

    assert!(failure.lacks_an_artifact, "{}", failure.report);
}

/// Syncs the project of [`write_processor_project`] in `root` with `mode`
/// and the selected network policy. Include each Maven invocation in failures.
///
/// No Maven run has a limit of its own: a loaded machine takes many times as
/// long as an idle one, and the test's limit (`.config/nextest.toml`) ends a
/// run that hangs.
fn sync_in(
    root: &Path,
    java_home: &Path,
    mode: crate::sync::CaptureMode,
    offline: bool,
) -> Result<crate::sync::ProjectConfig, Unbuilt> {
    let progress = std::sync::Arc::new(parking_lot::Mutex::new(Vec::new()));
    let sink = std::sync::Arc::clone(&progress);
    let mut options = SyncOptions::new(root.to_path_buf())
        .with_trust_policy(crate::TrustPolicy::ClientTrusted)
        .capture_mode(mode)
        .with_progress(move |line| sink.lock().push(line.to_owned()));
    options.offline = offline;
    options.build = mode == crate::sync::CaptureMode::Disabled;
    if mode == crate::sync::CaptureMode::Enabled {
        options.capture = crate::sync::capture::CaptureKit::prepare(java_home);
        assert!(options.capture.is_some(), "the capture plugin didn't build");
    }
    crate::sync::sync(root, &options).map_err(|error| Unbuilt {
        lacks_an_artifact: matches!(error, SyncError::NetworkUnavailable { offline: true, .. }),
        report: format!("{error}\n{}", progress.lock().join("\n")),
    })
}

/// REQ-6951: a Maven sync with capture off imports the model a capturing
/// sync imports, and the processor's generated class file is still built;
/// turning capture back on then records what the build captured, or says
/// that it compiled nothing, and never leaves the record of capture off.
#[test]
fn a_maven_sync_with_capture_off_keeps_the_model_and_a_later_sync_recaptures() {
    if vlie_common::testing::lacks("mvn on PATH", which::which("mvn").is_ok()) {
        return;
    }
    let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) else {
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    // Toggle capture on the same successfully compiled project. Keep the
    // compiler's genuine build records, but remove every main class so the
    // capture-off sync must actually invoke javac and recreate Gen.class.
    let Some(CapturedBuild {
        workspace,
        config: on,
        ..
    }) = captured_build(&java_home, GeneratedClass::Valid)
    else {
        return;
    };
    let root = workspace.path().canonicalize().unwrap();
    let classes = root.join("target/classes");
    assert!(classes.join("Gen.class").is_file());
    std::fs::remove_dir_all(&classes).unwrap();
    assert!(!classes.join("Gen.class").exists());
    let off = sync_in(&root, &java_home, crate::sync::CaptureMode::Disabled, true).unwrap();
    let shape = |config: &crate::sync::ProjectConfig| {
        config
            .modules
            .iter()
            .map(|m| (m.id.clone(), m.source_roots.len(), m.compilations.len()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        shape(&off),
        shape(&on),
        "capture off imports the same model"
    );
    assert!(
        root.join("target/classes/Gen.class").is_file(),
        "the processor's class file is still generated"
    );
    let record = crate::sync::capture::load_captured(&root).unwrap();
    assert!(record.disabled && record.compilations.is_empty() && record.off.is_empty());

    sync_in(&root, &java_home, crate::sync::CaptureMode::Enabled, true).unwrap();
    let record = crate::sync::capture::load_captured(&root).unwrap();
    assert!(!record.disabled, "capture is on again: {record:?}");
    assert!(
        !record.compilations.is_empty()
            || record
                .report()
                .is_some_and(|r| r.contains("compiled nothing")),
        "the sync captured something or says why not: {record:?}"
    );
}

/// per-compilation test compiler settings (`testRelease`,
/// `testSource`, `default-testCompile`) populate the `test` compilation
/// without altering `main`.
#[cfg(unix)]
#[test]
fn sync_maven_populates_test_compilation_release_and_args() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("pom.xml"), "<project></project>").unwrap();
    std::fs::create_dir_all(root.join("src/main/java")).unwrap();
    std::fs::create_dir_all(root.join("src/test/java")).unwrap();
    std::fs::create_dir_all(root.join("src/test/kotlin")).unwrap();
    let canon = root.canonicalize().unwrap();
    std::fs::write(
        root.join("mvnw"),
        format!(
            "#!/bin/sh\nmkdir -p .vlie\n\
             printf '' > .vlie/dependencies.txt\n\
             cat > .vlie/effective-pom.xml <<'EOF'\n\
<project>\n\
  <groupId>x</groupId><artifactId>gson</artifactId><version>1</version>\n\
  <properties>\n\
<maven.compiler.release>8</maven.compiler.release>\n\
<maven.compiler.testRelease>17</maven.compiler.testRelease>\n\
<kotlin.compiler.languageVersion>1.9</kotlin.compiler.languageVersion>\n\
<kotlin.compiler.apiVersion>1.8</kotlin.compiler.apiVersion>\n\
  </properties>\n\
  <build>\n\
<directory>{canon}/target</directory>\n\
<sourceDirectory>{canon}/src/main/java</sourceDirectory>\n\
<testSourceDirectory>{canon}/src/test/java</testSourceDirectory>\n\
<plugins>\n\
  <plugin><artifactId>kotlin-maven-plugin</artifactId><version>2.1.20</version></plugin>\n\
  <plugin>\n\
    <artifactId>maven-compiler-plugin</artifactId>\n\
    <configuration>\n\
      <release>8</release>\n\
    </configuration>\n\
    <executions>\n\
      <execution>\n\
        <id>default-testCompile</id>\n\
        <goals><goal>testCompile</goal></goals>\n\
        <configuration>\n\
          <compilerArgs><arg>-Xlint:all</arg></compilerArgs>\n\
        </configuration>\n\
      </execution>\n\
    </executions>\n\
  </plugin>\n\
</plugins>\n\
  </build>\n\
</project>\n\
EOF\nexit 0\n",
            canon = canon.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(root.join("mvnw"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let options = SyncOptions::new(root.to_path_buf());
    let project = sync_maven(root, &options).unwrap();
    let module = &project.modules[0];
    let compiler = module.compiler.as_ref().unwrap();
    assert_eq!(compiler.java_release, Some(8));
    assert_eq!(compiler.kotlin_version.as_deref(), Some("2.1.20"));
    assert_eq!(compiler.kotlin_language_version.as_deref(), Some("1.9"));
    assert_eq!(compiler.kotlin_api_version.as_deref(), Some("1.8"));
    let test = module
        .compilations
        .iter()
        .find(|c| c.name == "test")
        .unwrap();
    assert_eq!(test.java_release, Some(17));
    assert!(
        test.other_outputs.iter().any(|output| {
            output.compiler == "kotlinc"
                && Path::new(&output.path) == canon.join("target/test-classes")
        }),
        "{:?}",
        test.other_outputs
    );
    assert_eq!(
        test.java_compiler_args.as_deref(),
        Some(&["-Xlint:all".to_string()][..])
    );
}

/// Maven sync extracts plugin-declared JPMS module names from
/// `io.github.dmlloyd.module-info:module-info`, `moditect-maven-plugin`
/// (`<moduleInfo><name>`, `<moduleInfoSource>`, `<moduleInfoFile>`), and
/// manifest `Automatic-Module-Name` (`maven-jar-plugin`,
/// `maven-bundle-plugin`, `bnd-maven-plugin`), ignoring unexpanded
/// `${...}` placeholders.
#[cfg(unix)]
#[test]
fn sync_maven_extracts_plugin_declared_java_module_names() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("pom.xml"),
        "<project><modules><module>dmlloyd</module><module>moditect-name</module>\
          <module>moditect-src</module><module>moditect-file</module><module>jar-auto</module>\
          <module>bnd-auto</module><module>unexpanded</module></modules></project>",
    )
    .unwrap();
    for name in [
        "dmlloyd",
        "moditect-name",
        "moditect-src",
        "moditect-file",
        "jar-auto",
        "bnd-auto",
        "unexpanded",
    ] {
        std::fs::create_dir_all(root.join(name).join("src/main/java")).unwrap();
    }
    std::fs::write(
        root.join("moditect-file/src/main/java/module-info.java"),
        "/* license header */\n// comment\n\
            open module com.google.gson {\n    exports com.google.gson;\n}\n",
    )
    .unwrap();
    let canon = root.canonicalize().unwrap();
    std::fs::write(
        root.join("mvnw"),
        format!(
            "#!/bin/sh\nmkdir -p .vlie dmlloyd/.vlie moditect-name/.vlie moditect-src/.vlie \
                moditect-file/.vlie jar-auto/.vlie bnd-auto/.vlie unexpanded/.vlie\n\
             for m in dmlloyd moditect-name moditect-src moditect-file jar-auto \
                 bnd-auto unexpanded; do \
                 printf '' > \"$m/.vlie/dependencies.txt\"; done\n\
             cat > .vlie/effective-pom.xml <<'EOF'\n\
<projects>\n\
  <project>\n\
<groupId>x</groupId><artifactId>dmlloyd</artifactId><version>1</version>\n\
<build>\n\
  <directory>{canon}/dmlloyd/target</directory>\n\
  <sourceDirectory>{canon}/dmlloyd/src/main/java</sourceDirectory>\n\
  <plugins>\n\
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
      <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>\
      </plugin>\n\
    <plugin><groupId>io.github.dmlloyd.module-info</groupId>\
      <artifactId>module-info</artifactId><executions><execution><configuration>\
      <moduleName>io.netty.buffer</moduleName></configuration></execution></executions></plugin>\n\
  </plugins>\n\
</build>\n\
  </project>\n\
  <project>\n\
<groupId>x</groupId><artifactId>moditect-name</artifactId><version>1</version>\n\
<build>\n\
  <directory>{canon}/moditect-name/target</directory>\n\
  <sourceDirectory>{canon}/moditect-name/src/main/java</sourceDirectory>\n\
  <plugins>\n\
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
      <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>\
      </plugin>\n\
    <plugin><groupId>org.moditect</groupId><artifactId>moditect-maven-plugin</artifactId>\
      <executions><execution><goals><goal>add-module-info</goal></goals><configuration>\
      <module><moduleInfo><name>org.hibernate.validator</name></moduleInfo></module>\
      </configuration></execution></executions></plugin>\n\
  </plugins>\n\
</build>\n\
  </project>\n\
  <project>\n\
<groupId>x</groupId><artifactId>moditect-src</artifactId><version>1</version>\n\
<build>\n\
  <directory>{canon}/moditect-src/target</directory>\n\
  <sourceDirectory>{canon}/moditect-src/src/main/java</sourceDirectory>\n\
  <plugins>\n\
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
      <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>\
      </plugin>\n\
    <plugin><groupId>org.moditect</groupId><artifactId>moditect-maven-plugin</artifactId>\
      <configuration><module>\
      <moduleInfoSource>\
      module org.hibernate.validator.cdi {{ exports org.hibernate.validator.cdi; }}\
      </moduleInfoSource></module></configuration></plugin>\n\
  </plugins>\n\
</build>\n\
  </project>\n\
  <project>\n\
<groupId>x</groupId><artifactId>moditect-file</artifactId><version>1</version>\n\
<build>\n\
  <directory>{canon}/moditect-file/target</directory>\n\
  <sourceDirectory>{canon}/moditect-file/src/main/java</sourceDirectory>\n\
  <plugins>\n\
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
      <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>\
      </plugin>\n\
    <plugin><groupId>org.moditect</groupId><artifactId>moditect-maven-plugin</artifactId>\
      <configuration><module><moduleInfoFile>src/main/java/module-info.java</moduleInfoFile>\
      </module></configuration></plugin>\n\
  </plugins>\n\
</build>\n\
  </project>\n\
  <project>\n\
<groupId>x</groupId><artifactId>jar-auto</artifactId><version>1</version>\n\
<build>\n\
  <directory>{canon}/jar-auto/target</directory>\n\
  <sourceDirectory>{canon}/jar-auto/src/main/java</sourceDirectory>\n\
  <plugins>\n\
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
      <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>\
      </plugin>\n\
    <plugin><artifactId>maven-jar-plugin</artifactId><configuration><archive><manifestEntries>\
      <Automatic-Module-Name>org.apache.maven.impl</Automatic-Module-Name></manifestEntries>\
      </archive></configuration></plugin>\n\
  </plugins>\n\
</build>\n\
  </project>\n\
  <project>\n\
<groupId>x</groupId><artifactId>bnd-auto</artifactId><version>1</version>\n\
<build>\n\
  <directory>{canon}/bnd-auto/target</directory>\n\
  <sourceDirectory>{canon}/bnd-auto/src/main/java</sourceDirectory>\n\
  <plugins>\n\
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
      <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>\
      </plugin>\n\
    <plugin><artifactId>bnd-maven-plugin</artifactId><configuration>\
      <bnd>Automatic-Module-Name: org.example.bnd</bnd></configuration></plugin>\n\
  </plugins>\n\
</build>\n\
  </project>\n\
  <project>\n\
<groupId>x</groupId><artifactId>unexpanded</artifactId><version>1</version>\n\
<build>\n\
  <directory>{canon}/unexpanded/target</directory>\n\
  <sourceDirectory>{canon}/unexpanded/src/main/java</sourceDirectory>\n\
  <plugins>\n\
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
      <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>\
      </plugin>\n\
    <plugin><artifactId>maven-jar-plugin</artifactId><configuration><archive><manifestEntries>\
      <Automatic-Module-Name>${{javaModuleName}}</Automatic-Module-Name></manifestEntries>\
      </archive></configuration></plugin>\n\
  </plugins>\n\
</build>\n\
  </project>\n\
</projects>\n\
EOF\nexit 0\n",
            canon = canon.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(root.join("mvnw"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let options = SyncOptions::new(root.to_path_buf());
    let project = sync_maven(root, &options).unwrap();
    let declared = |id: &str| {
        project
            .modules
            .iter()
            .find(|m| m.id == id)
            .and_then(|m| m.declared_java_module.as_deref())
    };
    assert_eq!(declared(":dmlloyd"), Some("io.netty.buffer"));
    assert_eq!(declared(":moditect-name"), Some("org.hibernate.validator"));
    assert_eq!(
        declared(":moditect-src"),
        Some("org.hibernate.validator.cdi")
    );
    assert_eq!(declared(":moditect-file"), Some("com.google.gson"));
    assert_eq!(declared(":jar-auto"), Some("org.apache.maven.impl"));
    assert_eq!(declared(":bnd-auto"), Some("org.example.bnd"));
    assert_eq!(declared(":unexpanded"), None);
}

#[test]
fn maven_compiler_proc_property_and_execution_processor_paths_with_classifier() {
    let pom = r#"<project>
        <groupId>x</groupId><artifactId>app</artifactId><version>1</version>
        <properties>
            <maven.compiler.proc>full</maven.compiler.proc>
        </properties>
        <build>
            <directory>/tmp/app/target</directory>
            <sourceDirectory>/tmp/app/src/main/java</sourceDirectory>
            <plugins>
                <plugin>
                    <artifactId>maven-compiler-plugin</artifactId>
                    <executions>
                        <execution>
                            <id>default-compile</id>
                            <goals><goal>compile</goal></goals>
                            <configuration>
                                <annotationProcessorPaths>
                                    <annotationProcessorPath>
                                        <groupId>io.vertx</groupId>
                                        <artifactId>vertx-codegen</artifactId>
                                        <version>5.0.0</version>
                                        <classifier>processor</classifier>
                                    </annotationProcessorPath>
                                </annotationProcessorPaths>
                            </configuration>
                        </execution>
                    </executions>
                </plugin>
            </plugins>
        </build>
    </project>"#;
    let reactor = parse_reactor(pom);
    assert_eq!(reactor.len(), 1);
    let args = &reactor[0].level.options;
    assert!(
        args.iter().any(|a| a == "-proc:full"),
        "maven.compiler.proc property must emit -proc:full, got {args:?}"
    );
    assert_eq!(
        reactor[0].level.processor_path,
        [JarArtifact {
            group: "io.vertx".into(),
            artifact: "vertx-codegen".into(),
            version: "5.0.0".into(),
            classifier: Some("processor".into()),
        }],
        "execution-level annotationProcessorPaths must give the processor path, classifier included"
    );
}

#[test]
fn extra_compile_execution_and_same_reactor_source_processor() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let canon = std::fs::canonicalize(root).unwrap();
    // `:proc` declares a processor service in its resources (unbuilt).
    let proc_meta = canon.join("proc/src/main/resources/META-INF/services");
    std::fs::create_dir_all(&proc_meta).unwrap();
    std::fs::write(
        proc_meta.join("javax.annotation.processing.Processor"),
        "org.example.MyProcessor\n",
    )
    .unwrap();
    std::fs::create_dir_all(canon.join("proc/src/main/java")).unwrap();
    // `:consumer` depends on `:proc` and has a Java21 multi-release execution.
    std::fs::create_dir_all(canon.join("consumer/src/main/java")).unwrap();
    std::fs::create_dir_all(canon.join("consumer/src/main/java21")).unwrap();
    std::fs::create_dir_all(canon.join("consumer/src/test/java")).unwrap();
    let custom_gen = canon.join("consumer/target/custom-gen/p");
    std::fs::create_dir_all(&custom_gen).unwrap();
    std::fs::write(custom_gen.join("Gen.java"), "package p; class Gen {}").unwrap();

    let marker = canon.join("ran_test_compile.txt");
    let proc_classes = canon.join("proc/target/classes");
    std::fs::write(
        root.join("mvnw"),
        format!(
            "#!/bin/sh\n\
case \"$*\" in\n\
  *effective-pom*)\n\
out=\"\"\n\
for a in \"$@\"; do case \"$a\" in -Doutput=*) out=\"${{a#-Doutput=}}\" ;; esac; done\n\
cat > \"$out\" <<'EOF'\n\
<projects>\n\
  <project>\n\
<groupId>x</groupId><artifactId>proc</artifactId><version>1.0</version>\n\
<build>\n\
  <directory>{canon}/proc/target</directory>\n\
  <sourceDirectory>{canon}/proc/src/main/java</sourceDirectory>\n\
  <resources><resource><directory>{canon}/proc/src/main/resources</directory></resource>\
    </resources>\n\
  <plugins>\n\
    <plugin><artifactId>maven-compiler-plugin</artifactId><executions><execution>\
      <id>default-compile</id><goals><goal>compile</goal></goals></execution></executions>\
      </plugin>\n\
  </plugins>\n\
</build>\n\
  </project>\n\
  <project>\n\
<groupId>x</groupId><artifactId>consumer</artifactId><version>1.0</version>\n\
<build>\n\
  <directory>{canon}/consumer/target</directory>\n\
  <sourceDirectory>{canon}/consumer/src/main/java</sourceDirectory>\n\
  <testSourceDirectory>{canon}/consumer/src/test/java</testSourceDirectory>\n\
  <plugins>\n\
    <plugin>\n\
      <artifactId>maven-compiler-plugin</artifactId>\n\
      <configuration><release>11</release>\
        <generatedSourcesDirectory>\
        {canon}/consumer/target/custom-gen</generatedSourcesDirectory></configuration>\n\
      <executions>\n\
        <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>\n\
        <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals>\
          </execution>\n\
        <execution>\n\
          <id>Java21</id>\n\
          <goals><goal>compile</goal></goals>\n\
          <configuration>\n\
            <release>21</release>\n\
            <compileSourceRoots>\
              <compileSourceRoot>{canon}/consumer/src/main/java21</compileSourceRoot>\
              </compileSourceRoots>\n\
            <multiReleaseOutput>true</multiReleaseOutput>\n\
          </configuration>\n\
        </execution>\n\
      </executions>\n\
    </plugin>\n\
  </plugins>\n\
</build>\n\
  </project>\n\
</projects>\n\
EOF\n\
mkdir -p \"{canon}/proc/.vlie\" \"{canon}/consumer/.vlie\"\n\
printf \"The following files have been resolved:\\n\" > \"{canon}/proc/.vlie/dependencies.txt\"\n\
printf \"The following files have been resolved:\
    \\n   x:proc:jar:1.0:compile:{proc_classes}\\n\" \
    > \"{canon}/consumer/.vlie/dependencies.txt\"\n\
exit 0\n\
;;\n\
  *test-compile*)\n\
echo \"$*\" > \"{marker}\"\n\
exit 0\n\
;;\n\
esac\n\
exit 0\n",
            canon = canon.display(),
            marker = marker.display(),
            proc_classes = proc_classes.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(root.join("mvnw"), std::fs::Permissions::from_mode(0o755)).unwrap();

    let options = SyncOptions::new(root.to_path_buf());
    let project = sync_maven(root, &options).unwrap();
    assert!(
        marker.is_file(),
        "same-reactor processor declared in :proc resources must trigger compile_processors"
    );
    let consumer = project
        .modules
        .iter()
        .find(|m| m.id == ":consumer")
        .unwrap();
    assert!(
        consumer
            .source_roots
            .iter()
            .any(|r| r.path.ends_with("consumer/target/custom-gen") && r.generated),
        "custom generatedSourcesDirectory must be registered as a generated root, got {:?}",
        consumer.source_roots
    );
    let java21 = consumer
        .compilations
        .iter()
        .find(|c| c.name == "Java21")
        .unwrap_or_else(|| {
            panic!(
                "extra compile execution with compileSourceRoots must \
                    create CompilationConfig, got {:?}",
                consumer.compilations
            )
        });
    assert_eq!(java21.java_release, Some(21));
    assert!(
        java21
            .source_roots
            .iter()
            .any(|r| r.ends_with("consumer/src/main/java21"))
    );
    let test_comp = consumer
        .compilations
        .iter()
        .find(|c| c.name == "test")
        .unwrap();
    assert!(
        test_comp.depends_on.iter().any(|d| d == "Java21"),
        "test compilation must depend on extra main compile execution Java21, got {:?}",
        test_comp.depends_on
    );
}

#[test]
fn maven_compiler_args_verbatim_test_target_and_empty_release_override() {
    let pom = r#"<projects>
        <project>
            <groupId>x</groupId><artifactId>http</artifactId><version>1</version>
            <properties>
                <maven.compiler.release>8</maven.compiler.release>
                <maven.compiler.source>8</maven.compiler.source>
                <maven.compiler.target>8</maven.compiler.target>
            </properties>
            <build>
                <directory>/tmp/http/target</directory>
                <sourceDirectory>/tmp/http/src/main/java</sourceDirectory>
                <plugins>
                    <plugin>
                        <artifactId>maven-compiler-plugin</artifactId>
                        <configuration>
                            <release combine.self="override"/>
                        </configuration>
                        <executions>
                            <execution><id>default-compile</id><goals><goal>compile</goal>
                              </goals></execution>
                        </executions>
                    </plugin>
                </plugins>
            </build>
        </project>
        <project>
            <groupId>x</groupId><artifactId>log4j-ep</artifactId><version>1</version>
            <build>
                <directory>/tmp/log4j/target</directory>
                <sourceDirectory>/tmp/log4j/src/main/java</sourceDirectory>
                <testSourceDirectory>/tmp/log4j/src/test/java</testSourceDirectory>
                <plugins>
                    <plugin>
                        <artifactId>maven-compiler-plugin</artifactId>
                        <configuration>
                            <source>1.6</source>
                            <target>1.6</target>
                            <testSource>25</testSource>
                            <testTarget>25</testTarget>
                            <annotationProcessorPaths>
                                <path><groupId>com.google.errorprone</groupId>
                                  <artifactId>error_prone_core</artifactId>
                                  <version>2.36.0</version></path>
                            </annotationProcessorPaths>
                            <compilerArgs>
                                <arg>-Alog4j.docgen.description=Apache Log4j Core</arg>
                                <arg>-Xplugin:ErrorProne</arg>
                            </compilerArgs>
                            <testCompilerArgs>
                                <arg>-Xplugin:ErrorProne</arg>
                            </testCompilerArgs>
                        </configuration>
                        <executions>
                            <execution><id>default-compile</id><goals><goal>compile</goal>
                              </goals></execution>
                            <execution><id>default-testCompile</id><goals>
                              <goal>testCompile</goal></goals></execution>
                        </executions>
                    </plugin>
                </plugins>
            </build>
        </project>
    </projects>"#;
    let reactor = parse_reactor(pom);
    assert_eq!(reactor.len(), 2);

    // Empty `<release combine.self="override"/>` clears maven.compiler.release.
    assert_eq!(
        reactor[0].level.release, None,
        "empty <release/> must clear inherited maven.compiler.release"
    );
    assert_eq!(reactor[0].level.source, Some(8));

    // `<compilerArgs><arg>` stays a single verbatim token (never whitespace-split).
    assert!(
        reactor[1]
            .level
            .args
            .iter()
            .any(|a| a == "-Alog4j.docgen.description=Apache Log4j Core"),
        "compilerArgs <arg> must stay verbatim, got {:?}",
        reactor[1].level.args
    );

    // `test_level` honors `<testTarget>25</testTarget>` and keeps the
    // plugin-level processor path.
    let test_args = &reactor[1].test_level.options;
    assert!(
        reactor[1]
            .test_level
            .processor_path
            .iter()
            .any(|jar| jar.artifact == "error_prone_core"),
        "plugin-level annotationProcessorPaths must reach the test compilation, got {:?}",
        reactor[1].test_level.processor_path
    );
    let target_idx = test_args.iter().position(|a| a == "-target").unwrap();
    assert_eq!(
        test_args[target_idx + 1],
        "25",
        "testTarget must override main target 1.6, got {test_args:?}"
    );
}

/// REQ-1127: a module that takes its source directories from a sibling
/// through `..`, as pmd's `pmd-scala_2.13` does, names them without the
/// `..`, so the model loads.
#[cfg(unix)]
#[test]
fn sync_maven_resolves_a_sibling_source_directory() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("pom.xml"),
        "<project><modules><module>app</module></modules></project>",
    )
    .unwrap();
    for source in ["main/java", "test/java", "extra/java"] {
        std::fs::create_dir_all(root.join("common/src").join(source)).unwrap();
    }
    std::fs::create_dir_all(root.join("app")).unwrap();
    let canon = root.canonicalize().unwrap();
    std::fs::write(
        root.join("mvnw"),
        format!(
            "#!/bin/sh\nmkdir -p app/.vlie; echo none > app/.vlie/dependencies.txt\n\
             for arg in \"$@\"; do case \"$arg\" in -Doutput=*) out=\"${{arg#-Doutput=}}\";; esac; done\n\
             case \"$*\" in *help:effective-pom*) cat > \"$out\" <<'EOF'\n\
<projects><project><groupId>g</groupId><artifactId>app</artifactId><version>1</version><build>\n\
<directory>{canon}/app/target</directory>\n\
<sourceDirectory>{canon}/app/../common/src/main/java</sourceDirectory>\n\
<testSourceDirectory>{canon}/app/../common/src/test/java</testSourceDirectory>\n\
<plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions>\n\
<execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>\n\
<execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>\n\
<execution>\n\
<id>extra</id><goals><goal>compile</goal></goals><configuration><compileSourceRoots>\n\
<compileSourceRoot>{canon}/app/../common/src/extra/java</compileSourceRoot>\n\
</compileSourceRoots></configuration></execution></executions></plugin></plugins>\n\
</build></project></projects>\n\
EOF\n;; esac\nexit 0\n",
            canon = canon.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(root.join("mvnw"), std::fs::Permissions::from_mode(0o755)).unwrap();

    sync_maven(root, &SyncOptions::new(root.to_path_buf())).unwrap();
    let project = crate::sync::load_project_config(root).unwrap().unwrap();

    let module = &project.modules[0];
    let mut roots: Vec<&str> = module
        .source_roots
        .iter()
        .map(|r| r.path.as_str())
        .collect();
    roots.sort_unstable();
    assert_eq!(
        roots,
        [
            "common/src/extra/java",
            "common/src/main/java",
            "common/src/test/java"
        ]
    );
    let extra = module
        .compilations
        .iter()
        .find(|c| c.name == "extra")
        .unwrap();
    assert_eq!(extra.source_roots, ["common/src/extra/java"]);
    let main = module
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .unwrap();
    assert_eq!(main.source_roots, ["common/src/main/java"]);
}

/// The module a Maven sync models for a single-module project whose
/// `maven-compiler-plugin` runs `executions` over the sources in `src` and
/// `test`.
#[cfg(unix)]
fn sync_with_compiler_executions(
    executions: &str,
    setup: impl FnOnce(&Path),
) -> crate::sync::ModuleConfig {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    for (path, source) in [
        ("src/module-info.java", "module m {}"),
        ("src/p/A.java", "package p; class A {}"),
        ("test/p/ATest.java", "package p; class ATest {}"),
    ] {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, source).unwrap();
    }
    setup(&root);
    std::fs::write(
        root.join("mvnw"),
        format!(
            "#!/bin/sh\nmkdir -p .vlie; echo none > .vlie/dependencies.txt\n\
             for arg in \"$@\"; do case \"$arg\" in -Doutput=*) out=\"${{arg#-Doutput=}}\";; esac; done\n\
             case \"$*\" in *help:effective-pom*) cat > \"$out\" <<'EOF'\n\
<projects><project><groupId>g</groupId><artifactId>m</artifactId><version>1</version><build>\n\
<directory>{canon}/target</directory>\n\
<sourceDirectory>{canon}/src</sourceDirectory>\n\
<testSourceDirectory>{canon}/test</testSourceDirectory>\n\
<plugins><plugin><artifactId>maven-compiler-plugin</artifactId>\n\
<configuration><release>8</release></configuration><executions>\n\
<execution><id>default-compile</id><goals><goal>compile</goal></goals>\n\
<configuration><excludes><exclude>module-info.java</exclude></excludes></configuration></execution>\n\
<execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>\n\
{executions}\n\
</executions></plugin></plugins>\n\
</build></project></projects>\n\
EOF\n;; esac\nexit 0\n",
            canon = root.display(),
            executions = executions.replace("${basedir}", &root.to_string_lossy()),
        ),
    )
    .unwrap();
    std::fs::set_permissions(root.join("mvnw"), std::fs::Permissions::from_mode(0o755)).unwrap();

    sync_maven(&root, &SyncOptions::new(root.clone())).unwrap();
    // Loading validates the model as the product reads it.
    let mut project = crate::sync::load_project_config(&root).unwrap().unwrap();
    project.modules.remove(0)
}

/// A compiler execution that compiles only the files it includes of a root
/// the default compilation also compiles, as Guava's `compile-java9` does,
/// leaves `main` and `test` in place beside it.
#[cfg(unix)]
#[test]
fn a_filtered_extra_execution_compiles_its_files_and_leaves_main() {
    let module = sync_with_compiler_executions(
        "<execution><id>compile-java9</id><goals><goal>compile</goal></goals>\
         <configuration><release>9</release>\
         <compileSourceRoots><compileSourceRoot>${basedir}/src</compileSourceRoot>\
         </compileSourceRoots>\
         <includes><include>module-info.java</include></includes></configuration></execution>",
        |_| {},
    );
    let compilation = |name: &str| module.compilations.iter().find(|c| c.name == name);
    let main = compilation("main").expect("main survives");
    assert_eq!(main.source_roots, ["src"]);
    assert_eq!(module.release_of(main), Some(8));
    assert!(main.source_filter.is_none());
    let java9 = compilation("compile-java9").unwrap();
    assert_eq!(java9.source_roots, ["src"]);
    assert_eq!(java9.java_release, Some(9));
    assert_eq!(
        java9.source_filter,
        Some(crate::sync::SourceFilter {
            includes: vec!["module-info.java".into()],
            excludes: Vec::new(),
        })
    );
    assert_eq!(java9.depends_on, ["main"]);
    let test = compilation("test").unwrap();
    assert!(test.depends_on.iter().any(|d| d == "main"));
    assert!(test.depends_on.iter().any(|d| d == "compile-java9"));
}

/// An extra execution with no file filter compiles its whole root, so a
/// default compilation that only had that root is gone, and `test` depends
/// on the compilations that remain.
#[cfg(unix)]
#[test]
fn an_unfiltered_extra_execution_that_takes_mains_root_leaves_no_dangling_edge() {
    let module = sync_with_compiler_executions(
        "<execution><id>whole</id><goals><goal>compile</goal></goals>\
         <configuration><release>9</release>\
         <compileSourceRoots><compileSourceRoot>${basedir}/src</compileSourceRoot>\
         </compileSourceRoots></configuration></execution>",
        |_| {},
    );
    assert!(module.compilations.iter().all(|c| c.name != "main"));
    let test = module
        .compilations
        .iter()
        .find(|c| c.name == "test")
        .unwrap();
    assert_eq!(test.depends_on, ["whole"]);
    assert_eq!(test.friend_compilations, ["whole"]);
}

/// A filtered execution on a root of its own compiles that root alone: the
/// default compilations don't gain it, and its `<excludes>` are its filter.
#[cfg(unix)]
#[test]
fn a_filtered_extra_execution_on_its_own_root_stays_out_of_main_and_test() {
    let module = sync_with_compiler_executions(
        "<execution><id>java9</id><goals><goal>compile</goal></goals>\
         <configuration><release>9</release>\
         <compileSourceRoots><compileSourceRoot>${basedir}/src9</compileSourceRoot>\
         </compileSourceRoots>\
         <excludes><exclude>**/gwt/**</exclude></excludes></configuration></execution>\
         <execution><id>java9-test</id><goals><goal>testCompile</goal></goals>\
         <configuration><release>9</release>\
         <compileSourceRoots><compileSourceRoot>${basedir}/test9</compileSourceRoot>\
         </compileSourceRoots>\
         <testIncludes><testInclude>**/*Test.java</testInclude></testIncludes>\
         <testExcludes><testExclude>Slow*.java</testExclude></testExcludes>\
         </configuration></execution>",
        |_| {},
    );
    let compilation = |name: &str| module.compilations.iter().find(|c| c.name == name).unwrap();
    assert_eq!(compilation("main").source_roots, ["src"]);
    assert_eq!(compilation("test").source_roots, ["test"]);
    assert_eq!(compilation("java9").source_roots, ["src9"]);
    assert_eq!(
        compilation("java9").source_filter,
        Some(crate::sync::SourceFilter {
            includes: Vec::new(),
            excludes: vec!["**/gwt/**".into()],
        })
    );
    assert_eq!(compilation("java9-test").source_roots, ["test9"]);
    assert_eq!(
        compilation("java9-test").source_filter,
        Some(crate::sync::SourceFilter {
            includes: vec!["**/*Test.java".into()],
            excludes: vec!["Slow*.java".into()],
        })
    );
}

#[cfg(unix)]
#[test]
fn generated_fallback_respects_extra_execution_and_empty_declared_outputs() {
    let module = sync_with_compiler_executions(
        "<execution><id>generated-test</id><goals><goal>testCompile</goal></goals>\
         <configuration><compileSourceRoots>\
         <compileSourceRoot>${basedir}/target/generated-sources/shared/test</compileSourceRoot>\
         </compileSourceRoots><testIncludes><testInclude>**/*.java</testInclude></testIncludes>\
         <generatedTestSourcesDirectory>${basedir}/target/generated-sources/empty/test\
         </generatedTestSourcesDirectory></configuration></execution>",
        |root| {
            for path in [
                "target/generated-sources/shared/main",
                "target/generated-sources/shared/test",
                "target/generated-sources/empty/main",
            ] {
                let dir = root.join(path);
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("Generated.java"), "class Generated {}").unwrap();
            }
            std::fs::create_dir_all(root.join("target/generated-sources/empty/test")).unwrap();
        },
    );
    let compilation = |name: &str| module.compilations.iter().find(|c| c.name == name).unwrap();
    let mut main = compilation("main").source_roots.clone();
    main.sort();
    assert_eq!(
        main,
        [
            "src",
            "target/generated-sources/empty/main",
            "target/generated-sources/shared/main"
        ]
    );
    assert_eq!(compilation("test").source_roots, ["test"]);
    assert_eq!(
        compilation("generated-test").source_roots,
        ["target/generated-sources/shared/test"]
    );
}

#[cfg(unix)]
#[test]
fn maven_sync_records_class_output_directories_for_default_and_extra_executions() {
    let module = sync_with_compiler_executions(
        "<execution><id>java9</id><goals><goal>compile</goal></goals>\
         <configuration><release>9</release>\
         <outputDirectory>${basedir}/target/classes-java9</outputDirectory>\
         <compileSourceRoots><compileSourceRoot>${basedir}/src9</compileSourceRoot>\
         </compileSourceRoots></configuration></execution>",
        |_| {},
    );
    let compilation = |name: &str| module.compilations.iter().find(|c| c.name == name).unwrap();
    assert!(
        compilation("main")
            .java_output
            .as_deref()
            .is_some_and(|p| p.ends_with("/target/classes")),
        "{:?}",
        compilation("main").java_output
    );
    assert!(
        compilation("test")
            .java_output
            .as_deref()
            .is_some_and(|p| p.ends_with("/target/test-classes")),
        "{:?}",
        compilation("test").java_output
    );
    assert!(
        compilation("java9")
            .java_output
            .as_deref()
            .is_some_and(|p| p.ends_with("/target/classes-java9")),
        "{:?}",
        compilation("java9").java_output
    );
}

#[cfg(unix)]
#[test]
fn maven_sync_persists_default_execution_and_explicit_dash_d_overrides() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    for (path, source) in [
        ("src/p/A.java", "package p; class A {}"),
        ("test/p/ATest.java", "package p; class ATest {}"),
        ("src9/p/B.java", "package p; class B {}"),
    ] {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, source).unwrap();
    }
    std::fs::write(
        root.join("mvnw"),
        format!(
            "#!/bin/sh\nmkdir -p .vlie; echo none > .vlie/dependencies.txt\n\
             for arg in \"$@\"; do case \"$arg\" in -Doutput=*) out=\"${{arg#-Doutput=}}\";; esac; done\n\
             case \"$*\" in *help:effective-pom*) cat > \"$out\" <<'EOF'\n\
<projects><project><groupId>g</groupId><artifactId>m</artifactId><version>1</version><build>\n\
<directory>{canon}/target</directory>\n\
<sourceDirectory>{canon}/src</sourceDirectory>\n\
<testSourceDirectory>{canon}/test</testSourceDirectory>\n\
<plugins><plugin><artifactId>maven-compiler-plugin</artifactId>\n\
<configuration><release>8</release></configuration><executions>\n\
<execution><id>default-compile</id><goals><goal>compile</goal></goals>\n\
<configuration>\n\
<outputDirectory>{canon}/target/custom-main</outputDirectory>\n\
<compilerArgs><arg>-encoding</arg><arg>-d</arg><arg>ignored</arg></compilerArgs>\n\
</configuration></execution>\n\
<execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals>\n\
<configuration>\n\
<outputDirectory>{canon}/target/custom-test</outputDirectory>\n\
<compilerArgs><arg>-d</arg><arg>target/arg-test-out</arg></compilerArgs>\n\
</configuration></execution>\n\
<execution><id>java9</id><goals><goal>compile</goal></goals>\n\
<configuration><release>9</release>\n\
<outputDirectory>{canon}/target/classes-java9</outputDirectory>\n\
<compilerArgs><arg>-d</arg><arg>target/arg-java9</arg></compilerArgs>\n\
<compileSourceRoots><compileSourceRoot>{canon}/src9</compileSourceRoot></compileSourceRoots>\n\
</configuration></execution>\n\
</executions></plugin></plugins>\n\
</build></project></projects>\n\
EOF\n;; esac\nexit 0\n",
            canon = root.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(root.join("mvnw"), std::fs::Permissions::from_mode(0o755)).unwrap();

    sync_maven(&root, &SyncOptions::new(root.clone())).unwrap();
    let project = crate::sync::load_project_config(&root).unwrap().unwrap();
    let module = &project.modules[0];
    let compilation = |name: &str| module.compilations.iter().find(|c| c.name == name).unwrap();
    assert!(
        compilation("main")
            .java_output
            .as_deref()
            .is_some_and(|p| p.ends_with("/target/custom-main")),
        "{:?}",
        compilation("main").java_output
    );
    assert!(
        compilation("test")
            .java_output
            .as_deref()
            .is_some_and(|p| p.ends_with("/target/arg-test-out")),
        "{:?}",
        compilation("test").java_output
    );
    assert!(
        compilation("java9")
            .java_output
            .as_deref()
            .is_some_and(|p| p.ends_with("/target/arg-java9")),
        "{:?}",
        compilation("java9").java_output
    );
}
