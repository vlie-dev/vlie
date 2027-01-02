// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fake Maven wrapper and persisted compiler status fixtures.

#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;

#[cfg(unix)]
pub(super) use vlie_sync_maven::build::COMPILE_RECORDS;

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

/// A built reactor of two aggregators, the root and `g`, and two modules:
/// `a`, with tests, and `b`, which `g` lists, with none, so only its main
/// compile record exists. With `sibling`, `b` depends on `a`. No model has
/// been synced yet.
#[cfg(unix)]
pub(super) fn fake_reactor(sibling: bool) -> tempfile::TempDir {
    let dir = fake_project(false);
    let root = dir.path().canonicalize().unwrap();
    std::fs::remove_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("pom.xml"),
        "<project><packaging>pom</packaging>\
         <modules><module>a</module><module>g</module></modules></project>",
    )
    .unwrap();
    std::fs::create_dir(root.join("g")).unwrap();
    std::fs::write(
        root.join("g/pom.xml"),
        "<project><packaging>pom</packaging>\
         <modules><module>../b</module></modules></project>",
    )
    .unwrap();
    for source in [
        "a/src/main/java/A.java",
        "a/src/test/java/ATest.java",
        "b/src/main/java/B.java",
    ] {
        let source = root.join(source);
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(source, "").unwrap();
    }
    for module in ["a", "b"] {
        std::fs::write(root.join(module).join("pom.xml"), "<project/>").unwrap();
    }
    std::fs::write(
        root.join("effective-pom.fixture"),
        effective_pom(&[root.clone(), root.join("a"), root.join("b"), root.join("g")]),
    )
    .unwrap();
    let entry = if sibling {
        format!(
            "   x:a:jar:1:compile:{}\n",
            root.join("a/target/classes").display()
        )
    } else {
        "   none\n".to_string()
    };
    std::fs::write(root.join("report-modules.fixture"), ".\na\nb\ng\n").unwrap();
    std::fs::write(
        root.join("b/deps.fixture"),
        format!("The following files have been resolved:\n{entry}"),
    )
    .unwrap();
    age(&root);
    for (module, records) in [("a", &COMPILE_RECORDS[..]), ("b", &COMPILE_RECORDS[..1])] {
        for record in records {
            let path = root.join(module).join("target").join(record);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "A.java\n").unwrap();
        }
    }
    dir
}

/// Sets every file and directory at and under `path` a minute back.
#[cfg(unix)]
pub(super) fn age(path: &Path) {
    if path.is_dir() {
        for entry in std::fs::read_dir(path).unwrap() {
            age(&entry.unwrap().path());
        }
    }
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    std::fs::File::open(path)
        .unwrap()
        .set_modified(old)
        .unwrap();
}

/// Writes `text` to `path` as a change made after the last build.
#[cfg(unix)]
pub(super) fn change(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(60))
        .unwrap();
}

/// Publish the initial deterministic model for a freshness decision.
#[cfg(unix)]
pub(super) fn first_sync(dir: &tempfile::TempDir) -> vlie_sync_core::ProjectConfig {
    sync_mock_model(
        dir,
        &vlie_sync_core::SyncOptions::new(dir.path().to_path_buf()),
    )
    .0
}

/// The goals the fake `mvnw` was asked to run, one line each.
#[cfg(unix)]
pub(super) fn calls(dir: &tempfile::TempDir) -> String {
    std::fs::read_to_string(dir.path().join("calls.log")).unwrap_or_default()
}

/// A report-producing Maven substitute. It obeys the output arguments of
/// the actual request and leaves the report-reading adapter under test.
#[cfg(unix)]
pub(super) fn mock_model_process(dir: &tempfile::TempDir) -> vlie_test_mocks::MockProcessRunner {
    use std::io;
    use vlie_core::ProcessOutput;

    let root = dir.path().canonicalize().unwrap();
    let program = root.join("mvnw");
    let process = vlie_test_mocks::MockProcessRunner::new();
    process.script_with(program, move |request| {
        let args: Vec<_> = request
            .args
            .iter()
            .map(|arg| arg.to_string_lossy())
            .collect();
        let argument = |prefix| {
            args.iter()
                .find_map(|arg| arg.strip_prefix(prefix))
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidInput, format!("missing {prefix}"))
                })
        };
        if args.iter().any(|arg| arg == "help:effective-pom") {
            let output = root.join(argument("-Doutput=")?);
            std::fs::copy(root.join("effective-pom.fixture"), output)?;
        }
        if args.iter().any(|arg| arg == "dependency:list") {
            let modules = std::fs::read_to_string(root.join("report-modules.fixture"))
                .unwrap_or_else(|_| ".".into());
            let report = argument("-DoutputFile=")?;
            for module in modules.lines() {
                let module = root.join(module);
                let output = module.join(report);
                if let Some(parent) = output.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                let text = std::fs::read(module.join("deps.fixture"))
                    .unwrap_or_else(|_| b"none\n".to_vec());
                std::fs::write(output, text)?;
            }
        }
        let stdout = if args.iter().any(|arg| arg == "help:evaluate") {
            std::fs::read(root.join("repository.fixture")).unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(ProcessOutput {
            success: true,
            code: Some(0),
            stdout,
            stderr: Vec::new(),
        })
    });
    process
}

/// Publish a model from the deterministic report-producing process.
#[cfg(unix)]
pub(super) fn sync_mock_model(
    dir: &tempfile::TempDir,
    options: &vlie_sync_core::SyncOptions,
) -> (
    vlie_sync_core::ProjectConfig,
    Vec<vlie_core::ProcessRequest>,
) {
    let process = mock_model_process(dir);
    sync_model_with_process(dir, options, &process)
}

#[cfg(unix)]
pub(super) fn sync_model_with_process(
    dir: &tempfile::TempDir,
    options: &vlie_sync_core::SyncOptions,
    process: &vlie_test_mocks::MockProcessRunner,
) -> (
    vlie_sync_core::ProjectConfig,
    Vec<vlie_core::ProcessRequest>,
) {
    sync_model_at_root_with_process(dir.path(), options, process)
}

/// Publish the model through the caller's actual root spelling, including
/// a workspace alias, while the mock process resolves the launcher normally.
#[cfg(unix)]
pub(super) fn sync_model_at_root_with_process(
    root: &Path,
    options: &vlie_sync_core::SyncOptions,
    process: &vlie_test_mocks::MockProcessRunner,
) -> (
    vlie_sync_core::ProjectConfig,
    Vec<vlie_core::ProcessRequest>,
) {
    let maven_opts = format!("-Dmaven.repo.local={}", root.join("repository").display());
    let environment = vlie_sync_core::SyncEnvironment::collect(
        [("PATH", ""), ("MAVEN_OPTS", maven_opts.as_str())],
        false,
    );
    let options = options
        .clone()
        .with_environment(environment)
        .with_trust_policy(vlie_project_model::TrustPolicy::ClientTrusted);
    let model = vlie_test_mocks::sync_backend::publish_extraction(root, &options, || {
        vlie_sync_maven::extract_with_process(root, &options, process)
    })
    .unwrap();
    assert!(!root.join("calls.log").exists());
    (model, process.recorded_requests())
}

#[cfg(unix)]
pub(super) fn generated_for_requests(requests: &[vlie_core::ProcessRequest]) -> bool {
    requests.iter().any(|request| {
        request
            .args
            .windows(2)
            .any(|pair| pair[0] == "process-test-sources" && pair[1] == "-Dmaven.main.skip=true")
    })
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
