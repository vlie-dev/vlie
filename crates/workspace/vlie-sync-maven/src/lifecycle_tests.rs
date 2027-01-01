// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::build::runs_processor_in_reactor;
use super::build::{BuildPhase, COMPILE_RECORDS, build_phase_line};
use super::toolchain::JarArtifact;
use super::*;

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

/// REQ-9515: a run's line names its goals and phases, not its options or
/// an option's value, and its seconds.
#[test]
fn a_maven_run_line_names_its_goals_and_seconds() {
    let args: Vec<String> = [
        "help:effective-pom",
        "-Doutput=/p/.vlie/effective-pom.xml",
        "dependency:list",
        "test-compile",
        "-pl",
        "core,api",
        "-am",
        "-q",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(
        run_line(&args, 3.66),
        "Maven run: help:effective-pom dependency:list test-compile, 3.7 s"
    );
}

/// REQ-9512, REQ-9516: the compiler settings name a processor, a
/// classpath archive declares one, or `-proc:none` turns both off.
#[cfg(unix)]
#[test]
fn a_module_runs_a_processor_its_settings_or_classpath_name() {
    let dir = tempfile::TempDir::new().unwrap();
    let with = archive(dir.path(), true).to_string_lossy().into_owned();
    let without = archive(dir.path(), false).to_string_lossy().into_owned();
    let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let mut seen = FxHashMap::default();
    assert!(runs_processor(
        &args(&["-processorpath", "/p.jar"]),
        None,
        &mut seen
    ));
    assert!(runs_processor(
        &args(&[]),
        Some(std::slice::from_ref(&with)),
        &mut seen
    ));
    assert!(!runs_processor(
        &args(&[]),
        Some(std::slice::from_ref(&without)),
        &mut seen
    ));
    let with_processor_path = JavaLevel {
        processor_path: vec![JarArtifact {
            group: "g".into(),
            artifact: "proc".into(),
            version: "1".into(),
            classifier: None,
        }],
        ..JavaLevel::default()
    };
    let empty_index = ReactorIndex::new(&[]);
    assert!(runs_processor_in_reactor(
        &with_processor_path,
        Some(&[without]),
        &[],
        &empty_index,
        None,
        &mut seen
    ));
    assert!(!runs_processor(
        &args(&["-proc:none"]),
        Some(std::slice::from_ref(&with)),
        &mut seen
    ));
    // `<compilerArgs>` come after the configuration's `-proc:`, and javac
    // keeps the last.
    let proc_none_then_full = JavaLevel {
        options: args(&["-proc:none"]),
        args: args(&["-proc:full"]),
        ..JavaLevel::default()
    };
    assert!(runs_processor_in_reactor(
        &proc_none_then_full,
        None,
        &[],
        &empty_index,
        None,
        &mut seen
    ));
    let proc_full_then_none = JavaLevel {
        options: args(&["-proc:full"]),
        args: args(&["-proc:none"]),
        ..JavaLevel::default()
    };
    assert!(!runs_processor_in_reactor(
        &proc_full_then_none,
        Some(&[with]),
        &[],
        &empty_index,
        None,
        &mut seen
    ));
}

/// A sibling can declare a source processor even if its installed jar
/// has not yet been rebuilt with the service declaration.
#[test]
fn custom_repository_sibling_processor_is_detected_from_sources() {
    let mut reactor = parse_reactor(
        r#"<project><groupId>com.g</groupId><artifactId>proc</artifactId>
           <version>1</version><build><directory>/r/proc/target</directory></build></project>"#,
    );
    reactor[0].declares_source_processor = true;
    let repository = Path::new("/data/m2cache");
    let entries = ["/data/m2cache/com/g/proc/1/proc-1.jar".to_string()];
    let index = ReactorIndex::new(&reactor);
    assert!(runs_processor_in_reactor(
        &JavaLevel::default(),
        Some(&entries),
        &reactor,
        &index,
        Some(repository),
        &mut FxHashMap::default(),
    ));
}

/// REQ-9515: the compile's line names what happened, and the seconds when
/// it ran.
#[test]
fn the_build_phase_line_says_whether_it_ran_and_for_how_long() {
    assert_eq!(
        build_phase_line(&BuildPhase::Skipped("no annotation processor")),
        "Maven build phase: skipped, no annotation processor"
    );
    assert_eq!(
        build_phase_line(&BuildPhase::Ran {
            goal: "test-compile",
            failed: false,
            fallback: None,
            seconds: 8.66,
        }),
        "Maven build phase: ran test-compile, 8.7 s"
    );
}

/// REQ-9515: a compile that failed says so, and the `compile` run after
/// it reports its own outcome; the seconds still close the line, as the
/// server comparison reads them.
#[test]
fn the_build_phase_line_names_a_failure_and_the_compile_after_it() {
    assert_eq!(
        build_phase_line(&BuildPhase::Ran {
            goal: "package",
            failed: true,
            fallback: None,
            seconds: 2.0,
        }),
        "Maven build phase: ran package (failed), 2.0 s"
    );
    assert_eq!(
        build_phase_line(&BuildPhase::Ran {
            goal: "test-compile",
            failed: true,
            fallback: Some(true),
            seconds: 12.34,
        }),
        "Maven build phase: ran test-compile (failed) then compile (succeeded), 12.3 s"
    );
    assert_eq!(
        build_phase_line(&BuildPhase::Ran {
            goal: "test-compile",
            failed: true,
            fallback: Some(false),
            seconds: 1.0,
        }),
        "Maven build phase: ran test-compile (failed) then compile (failed), 1.0 s"
    );
}

#[test]
fn processor_detection_respects_last_proc_flag() {
    let mut seen = FxHashMap::default();
    let level = JavaLevel {
        options: vec!["-proc:full".into()],
        args: vec!["-proc:none".into()],
        processor_path: vec![JarArtifact {
            group: "g".into(),
            artifact: "p".into(),
            version: "1".into(),
            classifier: None,
        }],
        ..JavaLevel::default()
    };
    let empty_index = ReactorIndex::new(&[]);
    assert!(!runs_processor_in_reactor(
        &level,
        None,
        &[],
        &empty_index,
        None,
        &mut seen
    ));
    assert!(runs_processor(
        &["-processorpath".into(), "/p.jar".into()],
        None,
        &mut seen
    ));
}

/// `reactor_member` matches a sibling output directory across canonical vs
/// aliased/verbatim spellings for both raw and pre-resolved reactors.
#[test]
fn reactor_member_matches_aliased_and_verbatim_sibling_outputs() {
    let dir = tempfile::TempDir::new().unwrap();
    let canonical = vlie_sync_inputs::build_inputs::resolved(dir.path());
    let mut reactor = parse_reactor(&effective_pom(std::slice::from_ref(&canonical)));
    assert_eq!(reactor.len(), 1);

    #[cfg(unix)]
    let alternate = {
        let alias_parent = tempfile::TempDir::new().unwrap();
        let alias = alias_parent.path().join("alias");
        std::os::unix::fs::symlink(&canonical, &alias).unwrap();
        (Some(alias_parent), alias)
    };
    #[cfg(windows)]
    let alternate = (
        None::<tempfile::TempDir>,
        dir.path().canonicalize().unwrap(),
    );

    let entry = alternate.1.join("target/classes");
    assert_eq!(
        ReactorIndex::new(&reactor).lookup(&reactor, &entry, None),
        Some((0, None))
    );
    reactor[0].dir = vlie_sync_inputs::build_inputs::resolved(&reactor[0].dir);
    reactor[0].build_dir = vlie_sync_inputs::build_inputs::resolved(&reactor[0].build_dir);
    reactor[0].paths_resolved = true;
    let index = ReactorIndex::new(&reactor);
    assert_eq!(index.lookup(&reactor, &entry, None), Some((0, None)));
    let test_entry = alternate.1.join("target/test-classes");
    assert_eq!(
        index.lookup(&reactor, &test_entry, None),
        Some((0, Some("test".into())))
    );
    drop(alternate);
}
