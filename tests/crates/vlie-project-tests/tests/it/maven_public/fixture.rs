// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fake Maven wrapper and persisted compiler status fixtures.

use std::path::{Path, PathBuf};

pub(super) const COMPILE_RECORDS: [&str; 2] = [
    "maven-status/maven-compiler-plugin/compile/default-compile/inputFiles.lst",
    "maven-status/maven-compiler-plugin/testCompile/default-testCompile/inputFiles.lst",
];

/// The effective POM `help:effective-pom` writes for a module at each of
/// `dirs`, in a reactor where there are several: its build directory
/// `target`, its conventional roots and the compiler's default
/// executions, which compile them.
pub(super) fn effective_pom(dirs: &[PathBuf]) -> String {
    let project = |dir: &PathBuf| {
        let name = dir.file_name().unwrap().to_string_lossy();
        let dir = dir.display();
        format!(
            "<project><groupId>x</groupId><artifactId>{name}</artifactId>\
             <version>1</version><build><directory>{dir}/target</directory>\
             <sourceDirectory>{dir}/src/main/java</sourceDirectory>\
             <testSourceDirectory>{dir}/src/test/java</testSourceDirectory>\
             <plugins><plugin><artifactId>maven-compiler-plugin</artifactId><executions>\
             <execution><id>default-compile</id><goals><goal>compile</goal></goals>\
             </execution><execution><id>default-testCompile</id><goals>\
             <goal>testCompile</goal></goals></execution></executions></plugin></plugins>\
             </build></project>"
        )
    };
    match dirs {
        [one] => project(one),
        many => format!(
            "<projects>{}</projects>",
            many.iter().map(project).collect::<String>()
        ),
    }
}

/// A single-module project whose `mvnw` is a script that logs its
/// arguments to `calls.log`, writes `deps.fixture`, where the test put
/// one, as the module's dependency list, answers a run that reads the
/// effective POM with the module's conventional roots, and succeeds at
/// the rest. With `built`, both compile records exist and are newer than
/// every source and the POM.
#[cfg(unix)]
pub(super) fn fake_project(built: bool) -> tempfile::TempDir {
    let dir = tempfile::TempDir::new().unwrap();
    let root = dir.path();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    std::fs::create_dir_all(root.join("src/main/java")).unwrap();
    std::fs::write(root.join("src/main/java/A.java"), "class A {}").unwrap();
    std::fs::write(
        root.join("effective-pom.fixture"),
        effective_pom(&[root.canonicalize().unwrap()]),
    )
    .unwrap();
    let script = root.join("mvnw");
    vlie_test_support::write_executable(
        &script,
        "#!/bin/sh\nhere=\"$(dirname \"$0\")\"\necho \"$@\" >> \"$here/calls.log\"\n\
         case \"$*\" in *dependency:list*) mkdir -p .vlie; \
         if [ -f \"$here/deps.fixture\" ]; then \
         cp \"$here/deps.fixture\" .vlie/dependencies.txt; \
         else echo none > .vlie/dependencies.txt; fi;; esac\n\
         case \"$1\" in help:effective-pom) mkdir -p .vlie; \
         cp \"$here/effective-pom.fixture\" .vlie/effective-pom.xml;; esac\nexit 0\n",
    )
    .unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    for file in ["pom.xml", "src/main/java/A.java"] {
        std::fs::File::options()
            .write(true)
            .open(root.join(file))
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
    for dir_path in ["src/main/java", "src/main", "src"] {
        std::fs::File::open(root.join(dir_path))
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
    if built {
        for record in COMPILE_RECORDS {
            let path = root.join("target").join(record);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "A.java\n").unwrap();
        }
    }
    dir
}

/// The goals the fake `mvnw` was asked to run, one line each.
#[cfg(unix)]
pub(super) fn calls(dir: &tempfile::TempDir) -> String {
    std::fs::read_to_string(dir.path().join("calls.log")).unwrap_or_default()
}

/// Whether a run compiled: a `test-compile` that skips no javac.
#[cfg(unix)]
pub(super) fn ran_test_compile(dir: &tempfile::TempDir) -> bool {
    calls(dir).lines().any(|l| l.starts_with("test-compile"))
}

/// Whether a run generated sources without compiling them.
#[cfg(unix)]
pub(super) fn generated_sources(dir: &tempfile::TempDir) -> bool {
    calls(dir)
        .lines()
        .any(|l| l.contains("process-test-sources -Dmaven.main.skip=true"))
}

/// An archive in `dir` that declares an annotation processor, as an
/// annotation processor's jar does, or that declares none.
#[cfg(unix)]
pub(super) fn archive(dir: &Path, processor: bool) -> PathBuf {
    use std::io::Write;
    let path = dir.join(if processor { "proc.jar" } else { "lib.jar" });
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    let name = if processor {
        "META-INF/services/javax.annotation.processing.Processor"
    } else {
        "META-INF/MANIFEST.MF"
    };
    writer.start_file(name, options).unwrap();
    writer.write_all(b"p.Gen\n").unwrap();
    writer.finish().unwrap();
    path
}
