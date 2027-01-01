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

/// The daemon and stock launcher share model, recovery, capture and failure
/// handling. Use a child process to isolate PATH and the local repository.
#[cfg(unix)]
#[test]
fn maven_daemon_selection_and_model_parity() {
    use std::os::unix::fs::symlink;

    const PROBE: &str = "VLIE_TEST_MAVEN_DAEMON_PATH";
    if std::env::var_os(PROBE).is_none() {
        let bin = tempfile::TempDir::new().unwrap();
        for name in ["mkdir", "cp"] {
            symlink(which::which(name).unwrap(), bin.path().join(name)).unwrap();
        }
        let home = bin.path().join("home");
        std::fs::create_dir_all(home.join(".m2")).unwrap();
        // A file where the default repository should be forces the same
        // writable repository fallback for every launcher.
        std::fs::write(home.join(".m2/repository"), "blocked").unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "sync::maven::lifecycle_tests::maven_daemon_selection_and_model_parity",
            ])
            .env(PROBE, bin.path())
            .env("PATH", bin.path())
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", bin.path().join("cache"))
            .env_remove("MAVEN_OPTS")
            .env_remove("MAVEN_ARGS")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }

    let bin = PathBuf::from(std::env::var_os(PROBE).unwrap());
    let dir = fake_project(false);
    let root = dir.path().canonicalize().unwrap();
    let wrapper = root.join("mvnw");
    let jar = archive(&root, false);
    std::fs::write(
        root.join("deps.fixture"),
        format!(
            "The following files have been resolved:\n   example:library:jar:1:compile:{}\n",
            jar.display()
        ),
    )
    .unwrap();
    std::fs::write(
        root.join("tree.fixture"),
        "example:app:jar:1\n\\- example:library:jar:1:compile\n",
    )
    .unwrap();
    for launcher in [&wrapper, &bin.join("mvn"), &bin.join("mvnd")] {
        vlie_test_support::write_executable(launcher, DAEMON_PARITY_SCRIPT).unwrap();
    }
    let options = SyncOptions::new(root.clone()).offline_if(true);
    let run = |options: &SyncOptions, mode: &str, daemon: Option<bool>, expected: &str| {
        if let Some(daemon) = daemon {
            std::fs::write(
                root.join(".vlie.toml"),
                format!("[sync.maven]\ndaemon = {daemon}\n"),
            )
            .unwrap();
        }
        std::fs::write(root.join("mode"), format!("{mode}\n")).unwrap();
        let options = options.configured(&root).unwrap();
        let launcher = vlie_sync_core::inspect_launcher(&root, None)
            .launcher
            .unwrap()
            .unwrap();
        let path = match launcher {
            vlie_sync_core::Launcher::Wrapper { path, .. }
            | vlie_sync_core::Launcher::System(path) => path,
        };
        assert_eq!(path.file_name().unwrap(), expected);
        std::fs::write(root.join("launcher.log"), "").unwrap();
        std::fs::write(root.join("calls.log"), "").unwrap();
        let result = extract(&root, &options).map(|extracted| extracted.config);
        let log = calls(&dir);
        assert!(!log.is_empty());
        assert_eq!(
            std::fs::read_to_string(root.join("launcher.log")).unwrap(),
            format!("{expected}\n").repeat(log.lines().count())
        );
        for line in log.lines() {
            assert!(line.contains(" -B"), "{line}");
            assert_eq!(line.contains(" -o"), options.offline, "{line}");
            assert!(line.contains("-Dmaven.repo.local="), "{line}");
            assert!(line.contains(NO_BUILD_CACHE), "{line}");
            assert_eq!(line.contains("--serial --raw-streams"), expected == "mvnd");
        }
        (result, log.replace(" --serial --raw-streams", ""))
    };
    let successful = |options: &SyncOptions, mode, daemon, expected| {
        let (model, log) = run(options, mode, daemon, expected);
        let model = model.unwrap();
        assert_eq!(model.jar_pool.len(), 1, "{model:?}");
        assert_eq!(model.jar_pool[0].path, jar.to_string_lossy());
        (serde_json::to_value(model).unwrap(), log)
    };
    let stock = successful(&options, "success", None, "mvnw");
    assert_eq!(successful(&options, "success", Some(true), "mvnd"), stock);
    assert_eq!(successful(&options, "success", Some(false), "mvnw"), stock);
    let saved_wrapper = root.join("saved-wrapper");
    std::fs::rename(&wrapper, &saved_wrapper).unwrap();
    assert_eq!(successful(&options, "success", Some(false), "mvn"), stock);
    assert_eq!(successful(&options, "success", Some(true), "mvnd"), stock);

    for mode in ["recovery", "failure"] {
        let (stock_model, stock_log) = successful(&options, mode, Some(false), "mvn");
        assert_eq!(
            successful(&options, mode, Some(true), "mvnd"),
            (stock_model.clone(), stock_log.clone())
        );
        if mode == "recovery" {
            assert_eq!(stock_log.lines().count(), 2, "{stock_log}");
            assert!(
                stock_log.contains("fallback-reactor/pom.xml"),
                "{stock_log}"
            );
        } else {
            assert!(
                stock_model["failed_builds"][0]["error"]
                    .as_str()
                    .unwrap()
                    .contains("Failed to execute goal")
            );
        }
    }
    for mode in ["network", "online-network", "no-jvm", "fatal"] {
        let options = options.clone().offline_if(mode != "online-network");
        let (stock_error, stock_log) = run(&options, mode, Some(false), "mvn");
        let (daemon_error, daemon_log) = run(&options, mode, Some(true), "mvnd");
        let stock_error = stock_error.unwrap_err();
        let daemon_error = daemon_error.unwrap_err();
        assert_eq!(stock_log, daemon_log);
        assert_eq!(stock_error.to_string(), daemon_error.to_string());
        for error in [stock_error, daemon_error] {
            match mode {
                "network" => assert!(matches!(
                    error,
                    SyncError::Download(ref failures)
                        if matches!(failures.as_slice(), [failure] if failure.offline)
                )),
                "online-network" => assert!(matches!(
                    error,
                    SyncError::Download(ref failures)
                        if matches!(failures.as_slice(), [failure] if !failure.offline)
                )),
                "no-jvm" => assert!(matches!(error, SyncError::NoJvm)),
                _ => assert!(matches!(error, SyncError::MavenFailed(_))),
            }
        }
    }

    std::fs::rename(saved_wrapper, &wrapper).unwrap();
    std::fs::remove_file(bin.join("mvnd")).unwrap();
    assert_eq!(successful(&options, "success", Some(true), "mvnw"), stock);
    std::fs::remove_file(wrapper).unwrap();
    assert_eq!(successful(&options, "success", Some(true), "mvn"), stock);
    assert_eq!(successful(&options, "success", Some(false), "mvn"), stock);
    std::fs::copy(bin.join("mvn"), bin.join("mvnd")).unwrap();

    // A daemon starts before the compile and may fork javac with no capture
    // environment. Run real javac through both fake launchers and compare
    // the diagnostics written by the per-sync compiler launcher.
    if let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) {
        super::compilation_tests::write_processor_project(
            &root,
            &java_home,
            super::compilation_tests::GeneratedClass::Valid,
        );
        let captured = |daemon, launcher| {
            let kit = vlie_sync_core::capture::CaptureKit::prepare(&java_home, &options)
                .expect("capture plugin builds");
            let mut options = options.clone().build();
            options.capture = Some(kit.clone());
            let (model, log) = run(&options, "capture", Some(daemon), launcher);
            let model = model.unwrap();
            assert!(log.contains("test-compile"), "{log}");
            assert!(log.contains("-Dmaven.compiler.fork=true"), "{log}");
            let capture = vlie_sync_core::capture::collect(&root, &model, &kit)
                .expect("the capture is readable")
                .expect("javac capture was written");
            assert!(capture.off.is_empty(), "{capture:?}");
            assert!(
                capture
                    .compilations
                    .iter()
                    .flat_map(|compile| &compile.diagnostics)
                    .any(|diagnostic| diagnostic.key == "compiler.warn.proc.messager"),
                "{capture:?}"
            );
            assert!(
                capture
                    .compilations
                    .iter()
                    .flat_map(|compile| &compile.generated)
                    .any(|class| class.name == "Gen"),
                "{capture:?}"
            );
            assert!(!kit.dir.exists());
            let normalized_log = log
                .lines()
                .map(|line| {
                    line.split_whitespace()
                        .map(|arg| {
                            if arg.starts_with("-Dmaven.compiler.executable=") {
                                "-Dmaven.compiler.executable=<per-sync>"
                            } else {
                                arg
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect::<Vec<_>>();
            (
                capture,
                serde_json::to_value(model).unwrap(),
                normalized_log,
            )
        };
        assert_eq!(captured(false, "mvn"), captured(true, "mvnd"));
    } else {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
    }
}

/// The daemon emits serial/raw Maven messages, but may place errors on
/// stderr and use different launcher diagnostics and boilerplate.
#[cfg(unix)]
const DAEMON_PARITY_SCRIPT: &str = r#"#!/bin/sh
launcher=${0##*/}
printf '%s\n' "$launcher" >> launcher.log
printf '%s\n' "$*" >> calls.log
read -r mode < mode
error() {
    if [ "$launcher" = mvnd ]; then printf '%s\n' "$1" >&2; else printf '%s\n' "$1"; fi
}
case "$mode" in
    no-jvm)
        if [ "$launcher" = mvnd ]; then
            printf '%s\n' 'java.lang.IllegalStateException: Could not get value for Environment.JAVA_HOME' >&2
        else
            printf '%s\n' 'The JAVA_HOME environment variable is not defined correctly' >&2
        fi
        exit 1;;
    network)
        error '[ERROR] Cannot access central in offline mode and the artifact example:library:jar:1 has not been downloaded'
        exit 1;;
    online-network)
        error '[ERROR] Failed to transfer artifact example:library:jar:1: java.net.UnknownHostException: repo.example.test'
        exit 1;;
    fatal)
        error '[ERROR] Non-parseable POM -> [Help 1]'
        exit 1;;
esac
case "$1" in
    help:effective-pom)
        if [ "$launcher" = mvnd ]; then
            printf '%s\n' 'WARNING: A restricted method in java.lang.foreign.MemorySegment has been called' >&2
        fi
        mkdir -p .vlie
        cp effective-pom.fixture .vlie/effective-pom.xml
        if [ "$mode" = recovery ]; then
            cp tree.fixture .vlie/dependencies.txt
        else
            cp deps.fixture .vlie/dependencies.txt
        fi
        if [ "$mode" = failure ]; then
            error '[ERROR] Failed to execute goal on project app: generation failed -> [Help 1]'
            if [ "$launcher" = mvnd ]; then
                error '[ERROR]   mvn <args> -r'
            else
                error '[ERROR]   mvn <args> -rf :app'
            fi
        fi;;
    -f)
        cp deps.fixture .vlie/fallback-reactor/m0/deps.txt
        printf '%s\n' "$PWD/repository" > .vlie/local-repository.txt
        printf '%s\n' '[INFO] BUILD SUCCESS';;
    test-compile)
        if [ "$launcher" = mvnd ]; then unset VLIE_CAPTURE_DIR; fi
        for arg in "$@"; do
            case "$arg" in -Dmaven.compiler.executable=*) javac=${arg#*=};; esac
        done
        mkdir -p target/classes
        "$javac" -proc:full -processorpath "$PWD/proc-classes" -processor proc.Gen -d "$PWD/target/classes" "$PWD/src/main/java/A.java" || exit 1;;
esac
exit 0
"#;
