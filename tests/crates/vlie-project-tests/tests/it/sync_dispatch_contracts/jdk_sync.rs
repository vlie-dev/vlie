// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JDK discovery through [`sync`]: the capture a sync makes with no
//! `JAVA_HOME` and version-manager shims on the path. Each sync runs in a
//! child process of the test binary, with that environment of its own.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use vlie_test_support::lacks;

use vlie_sync_core::capture::{CapturedModel, load_captured};
use vlie_sync_core::jdk;
use vlie_sync_core::options::{BuildTool, SyncOptions};
use vlie_sync_dispatch::sync;

/// The root the child process syncs; unset in an ordinary test run.
const CHILD_ROOT: &str = "VLIE_TEST_SYNC_ROOT";

/// The child's sync. Does nothing unless a test here started it.
#[test]
fn child_sync() {
    let Some(root) = std::env::var_os(CHILD_ROOT).map(PathBuf::from) else {
        return;
    };
    let mut options = SyncOptions::new(root.clone())
        .with_trust_policy(vlie_sync_dispatch::TrustPolicy::ClientTrusted);
    options.build = true;
    // A nested build needs a grant of its own.
    let nested = root.join("nested");
    if nested.is_dir() {
        let config = root.with_file_name("trust");
        vlie_sync_dispatch::trust::trust_workspace_in(&nested, Some(&config)).expect("trust");
        options = options.with_trust_config_dir(config);
    }
    sync(&root, &options).expect("sync");
}

/// Syncs `root` in a child with no `JAVA_HOME` and `shims` first on `PATH`.
fn sync_behind(shims: &Path, root: &Path) -> CapturedModel {
    let old = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        std::iter::once(shims.to_path_buf()).chain(std::env::split_paths(&old)),
    )
    .expect("fixture");
    let output = Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "sync_dispatch_contracts::jdk_sync::child_sync",
            "--nocapture",
        ])
        .env(CHILD_ROOT, root)
        .env("PATH", path)
        .env_remove("JAVA_HOME")
        .output()
        .expect("child");
    assert!(output.status.success(), "{output:?}");
    assert!(root.join(".vlie/project.json").is_file(), "{output:?}");
    load_captured(root).unwrap_or_else(|| panic!("no captured.json: {output:?}"))
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("fixture")).expect("fixture");
    std::fs::write(path, text).expect("fixture");
}

fn script(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("fixture")).expect("fixture");
    vlie_test_support::write_executable(path, text).expect("fixture");
}

/// Shims for `java` and `javac` that resolve to one manager, which runs
/// `body` with the tool's name in `$tool`.
fn shims(dir: &Path, body: &str) -> PathBuf {
    let manager = dir.join("manager/bin/mise");
    script(&manager, &format!("#!/bin/sh\ntool=${{0##*/}}\n{body}\n"));
    let shims = dir.join("shims");
    std::fs::create_dir_all(&shims).expect("fixture");
    for tool in ["java", "javac"] {
        symlink(&manager, shims.join(tool)).expect("fixture");
    }
    shims
}

/// The JDK this machine's tests run builds on, when it has one and `tool`.
fn real_jdk(tool: &str, build_tool: BuildTool) -> Option<PathBuf> {
    if lacks(tool, which::which(tool).is_ok()) {
        return None;
    }
    let cwd = std::env::current_dir().expect("working directory");
    let options = SyncOptions::new(cwd.clone());
    let found = jdk::find(&cwd, build_tool, &options)
        .expect("discovery")
        .ok();
    lacks("a JDK", found.is_some());
    found
}

/// A Maven build at `dir` whose one source file draws `rawtypes`.
fn maven_sources(dir: &Path) {
    write(
        &dir.join("src/main/java/app/App.java"),
        "package app;\n\nclass App {\n    java.util.List raw;\n}\n",
    );
}

const MAVEN_HEAD: &str = "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\
<modelVersion>4.0.0</modelVersion><groupId>t</groupId><version>1</version>\
<properties><maven.compiler.release>17</maven.compiler.release></properties>\
<build><plugins><plugin><groupId>org.apache.maven.plugins</groupId>\
<artifactId>maven-compiler-plugin</artifactId><version>3.13.0</version>\
<configuration><compilerArgs><arg>-Xlint:rawtypes</arg></compilerArgs></configuration>\
</plugin></plugins></build>";

fn has_diagnostic(captured: &CapturedModel, key: &str, file_end: &str) -> bool {
    captured.compilations.iter().any(|c| {
        c.diagnostics
            .iter()
            .any(|d| d.key == key && d.file.as_deref().is_some_and(|f| f.ends_with(file_end)))
    })
}

#[test]
fn a_maven_sync_behind_shims_captures_javacs_diagnostic() {
    let Some(java_home) = real_jdk("mvn", BuildTool::Maven) else {
        return;
    };
    let tmp = tempfile::tempdir().expect("fixture");
    let dir = tmp.path().canonicalize().expect("fixture");
    let shims = shims(
        &dir,
        &format!("exec '{}/bin/'\"$tool\" \"$@\"", java_home.display()),
    );
    let root = dir.join("project");
    write(
        &root.join("pom.xml"),
        &format!("{MAVEN_HEAD}<artifactId>app</artifactId></project>"),
    );
    maven_sources(&root);
    let captured = sync_behind(&shims, &root);
    assert!(captured.off.is_empty(), "{captured:?}");
    assert!(
        has_diagnostic(&captured, "compiler.warn.raw.class.use", "app/App.java"),
        "{captured:?}"
    );
}

#[test]
fn a_nested_maven_build_is_captured_with_its_own_jdk() {
    let Some(java_home) = real_jdk("mvn", BuildTool::Maven) else {
        return;
    };
    let tmp = tempfile::tempdir().expect("fixture");
    let dir = tmp.path().canonicalize().expect("fixture");
    // A second JDK: the real one behind a home of its own, whose java logs
    // what it runs.
    let second = dir.join("second");
    let log = dir.join("second.log");
    let real = java_home.display();
    script(
        &second.join("bin/javac"),
        &format!("#!/bin/sh\nexec '{real}/bin/javac' \"$@\"\n"),
    );
    script(
        &second.join("bin/java"),
        &format!(
            "#!/bin/sh\necho \"$*\" >> '{}'\nexec '{real}/bin/java' \"$@\"\n",
            log.display()
        ),
    );
    std::fs::copy(java_home.join("release"), second.join("release")).expect("fixture");
    // The manager picks the second JDK in a directory that pins it. Maven's
    // launcher runs from the directory it was started in.
    let shims = shims(
        &dir,
        &format!(
            "if [ -f .second-jdk ]; then\n\
             if [ \"$1\" = -XshowSettings:properties ]; then\n\
             echo '    java.home = {second}' >&2; exit 0; fi\n\
             exec '{second}/bin/'\"$tool\" \"$@\"\nfi\n\
             exec '{real}/bin/'\"$tool\" \"$@\"",
            second = second.display()
        ),
    );
    let root = dir.join("project");
    write(
        &root.join("pom.xml"),
        &format!("{MAVEN_HEAD}<artifactId>app</artifactId></project>"),
    );
    maven_sources(&root);
    let nested = root.join("nested");
    write(&nested.join(".second-jdk"), "");
    write(
        &nested.join("pom.xml"),
        &format!(
            "{MAVEN_HEAD}<artifactId>parent</artifactId><packaging>pom</packaging>\
             <modules><module>lib</module></modules></project>"
        ),
    );
    write(
        &nested.join("lib/pom.xml"),
        "<project xmlns=\"http://maven.apache.org/POM/4.0.0\">\
         <modelVersion>4.0.0</modelVersion><parent><groupId>t</groupId>\
         <artifactId>parent</artifactId><version>1</version></parent>\
         <artifactId>lib</artifactId></project>",
    );
    write(
        &nested.join("lib/src/main/java/lib/Lib.java"),
        "package lib;\n\nclass Lib {\n    java.util.List raw;\n}\n",
    );
    let captured = sync_behind(&shims, &root);
    assert!(captured.off.is_empty(), "{captured:?}");
    assert!(
        has_diagnostic(&captured, "compiler.warn.raw.class.use", "lib/Lib.java"),
        "{captured:?}"
    );
    let ran = std::fs::read_to_string(&log).expect("the second java never ran");
    assert!(ran.contains("VlieCapture"), "{ran}");
}

#[test]
fn a_gradle_sync_behind_shims_captures_a_processors_warning() {
    let Some(java_home) = real_jdk("gradle", BuildTool::Gradle) else {
        return;
    };
    let tmp = tempfile::tempdir().expect("fixture");
    let dir = tmp.path().canonicalize().expect("fixture");
    let shims = shims(
        &dir,
        &format!("exec '{}/bin/'\"$tool\" \"$@\"", java_home.display()),
    );
    let root = dir.join("project");
    write(
        &root.join("settings.gradle"),
        "rootProject.name = 'p'\ninclude 'proc', 'app'\n",
    );
    write(&root.join("proc/build.gradle"), "plugins { id 'java' }\n");
    write(
        &root.join("proc/src/main/java/proc/Complain.java"),
        "package proc;\n\
         import java.util.Set;\n\
         import javax.annotation.processing.*;\n\
         import javax.lang.model.SourceVersion;\n\
         import javax.lang.model.element.*;\n\
         @SupportedAnnotationTypes(\"*\")\n\
         public class Complain extends AbstractProcessor {\n\
         \x20   public boolean process(Set<? extends TypeElement> types, RoundEnvironment env) {\n\
         \x20       for (Element e : env.getRootElements()) {\n\
         \x20           processingEnv.getMessager().printWarning(\"look\", e);\n\
         \x20       }\n\
         \x20       return false;\n\
         \x20   }\n\
         \x20   public SourceVersion getSupportedSourceVersion() { return SourceVersion.latest(); }\n\
         }\n",
    );
    write(
        &root.join(
            "proc/src/main/resources/META-INF/services/javax.annotation.processing.Processor",
        ),
        "proc.Complain\n",
    );
    write(
        &root.join("app/build.gradle"),
        "plugins { id 'java' }\ndependencies { annotationProcessor project(':proc') }\n",
    );
    write(
        &root.join("app/src/main/java/app/Target.java"),
        "package app;\n\nclass Target {}\n",
    );
    let captured = sync_behind(&shims, &root);
    assert!(captured.off.is_empty(), "{captured:?}");
    assert!(
        has_diagnostic(&captured, "compiler.warn.proc.messager", "app/Target.java"),
        "{captured:?}"
    );
}

#[test]
fn a_sync_that_finds_no_jdk_publishes_the_model_and_says_why() {
    let tmp = tempfile::tempdir().expect("fixture");
    let dir = tmp.path().canonicalize().expect("fixture");
    let shims = shims(&dir, "exit 1");
    let root = dir.join("project");
    write(&root.join("pom.xml"), "<project></project>");
    script(
        &root.join("mvnw"),
        &format!(
            "#!/bin/sh\nmkdir -p .vlie\nprintf '' > .vlie/dependencies.txt\n\
             cat > .vlie/effective-pom.xml <<'EOF'\n\
             <project><groupId>t</groupId><artifactId>app</artifactId><version>1</version>\n\
             <build><directory>{root}/target</directory></build></project>\nEOF\n",
            root = root.display()
        ),
    );
    let captured = sync_behind(&shims, &root);
    assert!(captured.compilations.is_empty());
    let reason = captured.off.join("\n");
    for step in [
        "JAVA_HOME is not set",
        "the java on the path",
        "the javac on the path resolves to",
    ] {
        assert!(reason.contains(step), "{reason}");
    }
}
