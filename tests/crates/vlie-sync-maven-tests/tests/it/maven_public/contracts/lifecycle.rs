// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashMap;
use std::path::Path;
use vlie_sync_maven::build::runs_processor_in_reactor;
use vlie_sync_maven::build::{BuildPhase, build_phase_line};
use vlie_sync_maven::toolchain::JarArtifact;
use vlie_sync_maven::{
    compiler::JavaLevel,
    pom::{ReactorIndex, parse_reactor},
    runner::run_line,
};

#[cfg(unix)]
use super::super::fixture::archive;
use super::super::fixture::effective_pom;

fn runs_processor(
    args: &[String],
    classpath: Option<&[String]>,
    archives: &mut FxHashMap<String, bool>,
) -> bool {
    let level = JavaLevel {
        args: args.to_vec(),
        ..JavaLevel::default()
    };
    let empty_index = ReactorIndex::new(&[]);
    runs_processor_in_reactor(&level, classpath, &[], &empty_index, None, archives)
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

#[test]
fn maven_unit_processor_detection_uses_javac_option_grammar() {
    let mut archives = FxHashMap::default();
    let cases: &[(&[&str], bool)] = &[
        (&["--processor-path", "processors.jar"], true),
        (&["--processor-path=processors.jar"], true),
        (&["--processor-module-path", "processors"], true),
        (&["--processor-module-path=processors"], true),
        (&["-Akey=value"], true),
        (&["-Xprint"], true),
        (&["--processor-path=processors.jar", "-proc:none"], false),
        (&["-proc:none", "-proc:full"], true),
        (&["-encoding", "-processor"], false),
        (&["-d", "-proc:full"], false),
        (&["-processor"], false),
        (&["-g"], false),
    ];
    for (args, expected) in cases {
        let args = args
            .iter()
            .map(|arg| (*arg).to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            runs_processor(&args, None, &mut archives),
            *expected,
            "{args:?}"
        );
    }
    assert!(archives.is_empty());
}

#[test]
fn maven_unit_best_effort_only_propagates_sync_ending_errors() {
    use std::time::Duration;
    use vlie_sync_core::{BuildTool, SyncError};
    use vlie_sync_maven::runner::best_effort;

    let ignored = best_effort(Err(SyncError::MavenFailed("plugin error".into())));
    assert!(matches!(ignored, Ok(None)));
    assert!(matches!(
        best_effort(Err(SyncError::NoJvm)),
        Err(SyncError::NoJvm)
    ));
    assert!(matches!(
        best_effort(Err(SyncError::Cancelled)),
        Err(SyncError::Cancelled)
    ));
    let after = Duration::from_secs(3);
    assert!(matches!(
        best_effort(Err(SyncError::Timeout { tool: BuildTool::Maven, after })),
        Err(SyncError::Timeout { tool: BuildTool::Maven, after: actual }) if actual == after
    ));
}

#[test]
fn maven_unit_run_description_omits_file_and_project_selectors() {
    let args = [
        "-f",
        "build/pom.xml",
        "-pl",
        "one,two",
        "-am",
        "compile",
        "-q",
    ]
    .map(String::from);
    assert_eq!(run_line(&args, 0.0), "Maven run: compile, 0.0 s");
    assert_eq!(run_line(&["-pl".into()], 1.0), "Maven run: , 1.0 s");
}

#[test]
fn maven_runner_unit_forwards_goals_and_options_as_one_request() {
    use std::{ffi::OsString, path::PathBuf};
    use vlie_core::ProcessOutput;
    use vlie_sync_core::{SyncEnvironment, SyncOptions};
    use vlie_sync_maven::runner::MavenRunner;
    use vlie_test_mocks::MockProcessRunner;

    let root = Path::new("workspace");
    let program = Path::new("tools/mvnd");
    let mut options = SyncOptions::new(root.to_path_buf()).with_environment(
        SyncEnvironment::collect([("JAVA_HOME", "jdk-home"), ("PATH", "tool-bin")], false),
    );
    options.offline = true;
    options.settings.maven.daemon = Some(true);
    options.settings.maven.profiles = vec!["ci".into(), "java".into()];
    options
        .settings
        .maven
        .properties
        .insert("project.mode".into(), "value with spaces".into());
    let process = MockProcessRunner::new();
    let output = ProcessOutput {
        success: true,
        code: Some(0),
        stdout: b"model".to_vec(),
        stderr: Vec::new(),
    };
    process.script_ok(program, output.clone());
    let runner = MavenRunner::new(
        program,
        root,
        &options,
        &process,
        Some(PathBuf::from("repo directory")),
    );
    assert_eq!(
        runner
            .run(&["help:effective-pom".into(), "-Doutput=output file".into()])
            .unwrap(),
        output
    );
    let requests = process.recorded_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].program, program);
    assert_eq!(requests[0].current_dir.as_deref(), Some(root));
    assert_eq!(
        requests[0].args,
        [
            "help:effective-pom",
            "-Doutput=output file",
            "-B",
            "--serial",
            "--raw-streams",
            "-o",
            "-Dmaven.repo.local=repo directory",
            "-Pci,java",
            "-Dproject.mode=value with spaces"
        ]
        .map(OsString::from)
    );
    assert!(
        requests[0]
            .envs
            .contains(&(OsString::from("JAVA_HOME"), OsString::from("jdk-home")))
    );
    assert!(
        requests[0]
            .envs
            .contains(&(OsString::from("PATH"), OsString::from("tool-bin")))
    );
}

#[test]
fn maven_runner_unit_plain_launcher_retains_output_and_propagates_port_errors() {
    use std::{
        io::ErrorKind,
        sync::{Arc, atomic::AtomicBool},
    };
    use vlie_core::ProcessOutput;
    use vlie_sync_core::{BuildTool, SyncEnvironment, SyncError, SyncOptions};
    use vlie_sync_maven::runner::MavenRunner;
    use vlie_test_mocks::MockProcessRunner;

    let root = Path::new("workspace");
    let program = Path::new("mvn");
    let options = SyncOptions::new(root.to_path_buf()).with_environment(SyncEnvironment::collect(
        std::iter::empty::<(&str, &str)>(),
        false,
    ));
    let process = MockProcessRunner::new();
    let runner = MavenRunner::new(program, root, &options, &process, None);
    let failed = ProcessOutput {
        success: false,
        code: Some(1),
        stdout: b"partial output".to_vec(),
        stderr: b"plugin failed".to_vec(),
    };
    process.script_ok(program, failed.clone());
    assert_eq!(runner.run(&["compile".into()]).unwrap(), failed);
    assert_eq!(
        process.recorded_requests()[0].args,
        ["compile", "-B"].map(std::ffi::OsString::from)
    );
    process.script_err(program, ErrorKind::TimedOut, "timed out");
    assert!(
        matches!(runner.run(&[]), Err(SyncError::Timeout { tool: BuildTool::Maven, after }) if after == options.timeout)
    );
    process.script_err(program, ErrorKind::Interrupted, "interrupted");
    assert!(matches!(runner.run(&[]), Err(SyncError::Cancelled)));
    process.script_err(program, ErrorKind::NotFound, "missing");
    assert!(
        matches!(runner.run(&[]), Err(SyncError::IoError(error)) if error.kind() == ErrorKind::NotFound)
    );
    process.script_ok(
        program,
        ProcessOutput {
            success: false,
            code: Some(1),
            stdout: Vec::new(),
            stderr: b"The JAVA_HOME environment variable is not defined correctly".to_vec(),
        },
    );
    assert!(matches!(runner.run(&[]), Err(SyncError::NoJvm)));
    let canceled = options.clone().cancellable(Arc::new(AtomicBool::new(true)));
    let canceled_runner = MavenRunner::new(program, root, &canceled, &process, None);
    let before = process.recorded_requests().len();
    assert!(matches!(
        canceled_runner.run(&[]),
        Err(SyncError::Cancelled)
    ));
    assert_eq!(process.recorded_requests().len(), before);
}
