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

/// REQ-9504: a single-module project built since it last changed gets no
/// build phase, neither a compile nor a generation.
#[cfg(unix)]
#[test]
fn a_built_single_module_project_runs_no_build_phase() {
    let dir = fake_project(true);
    let options = SyncOptions::new(dir.path().to_path_buf());
    sync_maven(dir.path(), &options).unwrap();
    assert!(!calls(&dir).contains("test-compile"), "{}", calls(&dir));
    assert!(dir.path().join(".vlie/project.json").is_file());
}

/// REQ-9518: the effective POM and both classpaths come from one Maven
/// run, with the build cache off, so a module the cache would serve
/// still writes its dependency list.
#[cfg(unix)]
#[test]
fn the_model_is_read_in_one_maven_run() {
    let dir = fake_project(true);
    let options = SyncOptions::new(dir.path().to_path_buf());
    sync_maven(dir.path(), &options).unwrap();
    let log = calls(&dir);
    let runs: Vec<&str> = log.lines().collect();
    assert_eq!(runs.len(), 1, "{log}");
    assert!(runs[0].starts_with("help:effective-pom"), "{log}");
    assert!(runs[0].contains("dependency:list"), "{log}");
    assert!(runs[0].contains(NO_BUILD_CACHE), "{log}");
}

/// REQ-9511, REQ-9516: a project that was never built generates its
/// sources in the model's run and compiles nothing, because no module
/// runs an annotation processor.
#[cfg(unix)]
#[test]
fn an_unbuilt_project_generates_sources_without_compiling() {
    let dir = fake_project(false);
    let options = SyncOptions::new(dir.path().to_path_buf());
    sync_maven(dir.path(), &options).unwrap();
    assert!(generated_sources(&dir), "{}", calls(&dir));
    assert!(!ran_test_compile(&dir), "{}", calls(&dir));
    assert_eq!(calls(&dir).lines().count(), 1, "{}", calls(&dir));
}

/// REQ-9512: an unbuilt module whose classpath holds an annotation
/// processor is compiled, and one whose classpath holds none isn't.
#[cfg(unix)]
#[test]
fn an_unbuilt_module_with_a_processor_is_compiled() {
    for processor in [true, false] {
        let dir = fake_project(false);
        let jar = archive(dir.path(), processor);
        std::fs::write(
            dir.path().join("deps.fixture"),
            format!(
                "\nThe following files have been resolved:\n   x:p:jar:1:provided:{}\n",
                jar.display()
            ),
        )
        .unwrap();
        let options = SyncOptions::new(dir.path().to_path_buf());
        sync_maven(dir.path(), &options).unwrap();
        assert_eq!(ran_test_compile(&dir), processor, "{}", calls(&dir));
    }
}

/// REQ-9514: under `--offline` every Maven run is offline.
#[cfg(unix)]
#[test]
fn every_maven_run_is_offline_under_offline() {
    let dir = fake_project(false);
    let options = SyncOptions::new(dir.path().to_path_buf()).offline().build();
    sync_maven(dir.path(), &options).unwrap();
    let log = calls(&dir);
    assert!(log.lines().count() >= 2, "{log}");
    assert!(
        log.lines().all(|l| l.split(' ').any(|a| a == "-o")),
        "{log}"
    );
}

/// REQ-9518, a module the model run writes no dependency list
/// for, as when a plugin fails on its parent, gets both classpaths from
/// its dependency tree, which the model run wrote, resolved in one more run
/// that starts no phase.
#[cfg(unix)]
#[test]
fn a_module_the_model_run_missed_gets_its_classpaths_from_its_tree() {
    let dir = fake_project(false);
    let root = dir.path();
    std::fs::write(
        root.join("pom.xml"),
        "<project><modules><module>child</module></modules></project>",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("child/src/main/java")).unwrap();
    std::fs::create_dir_all(root.join("child/src/test/java")).unwrap();
    std::fs::write(
        root.join("effective-pom.fixture"),
        effective_pom(&[
            root.canonicalize().unwrap(),
            root.join("child").canonicalize().unwrap(),
        ]),
    )
    .unwrap();
    vlie_test_support::write_executable(
        root.join("mvnw"),
        r#"#!/bin/sh
here="$(dirname "$0")"
echo "$@" >> "$here/calls.log"
case "$*" in
  *help:effective-pom*)
    mkdir -p .vlie child/.vlie
    cp effective-pom.fixture .vlie/effective-pom.xml
    # The tree is written, the list is not.
    printf 'x:child:jar:1\n+- org.a:lib:jar:1.0:compile\n\\- org.b:check:jar:2.0:test\n' \
      > child/.vlie/dependencies.txt
    exit 0;;
  *fallback-reactor*)
    cd .vlie/fallback-reactor || exit 1
    for d in m*; do
      case "$(tr -d '\n' < "$d/pom.xml")" in
        *'<artifactId>lib</artifactId>'*)
          echo "org.a:lib:jar:1.0:compile:$here/repository/org/a/lib/1.0/lib-1.0.jar" > "$d/deps.txt";;
        *'<artifactId>check</artifactId>'*)
          echo "org.b:check:jar:2.0:test:$here/repository/org/b/check/2.0/check-2.0.jar" > "$d/deps.txt";;
      esac
    done
    exit 0;;
esac
exit 0
"#,
    )
    .unwrap();
    let options = SyncOptions::new(root.to_path_buf());
    let project = sync_maven(root, &options).unwrap();
    let repository = root.canonicalize().unwrap().join("repository");
    let lib = repository.join("org/a/lib/1.0/lib-1.0.jar");
    let check = repository.join("org/b/check/2.0/check-2.0.jar");
    let child = project.modules.iter().find(|m| m.id == ":child").unwrap();
    let archives = |name: &str| -> Vec<PathBuf> {
        let compilation = child.compilations.iter().find(|c| c.name == name).unwrap();
        compilation
            .classpath
            .iter()
            .filter_map(|item| match item {
                ClasspathItem::Archive { index } => {
                    Some(PathBuf::from(&project.jar_pool[*index].path))
                }
                ClasspathItem::Compilation { .. } => None,
            })
            .collect()
    };
    assert_eq!(
        archives("main"),
        std::slice::from_ref(&lib),
        "{}",
        calls(&dir)
    );
    assert_eq!(archives("test"), [lib, check], "{}", calls(&dir));
    // The model run reads the tree, and one more run resolves it.
    let log = calls(&dir);
    assert_eq!(log.lines().count(), 2, "{log}");
    let model = log.lines().next().unwrap();
    assert!(model.contains("dependency:tree"), "{log}");
    assert!(!model.contains("build-classpath"), "{log}");
    assert!(
        log.lines().nth(1).unwrap().contains("help:evaluate"),
        "{log}"
    );
}

/// REQ-9518, an archive that names a Java module keeps its own
/// path, because Maven 3.9 outside batch mode writes a color code after
/// the path in the dependency list it writes to a file.
#[cfg(unix)]
#[test]
fn a_modular_archive_keeps_its_path_where_maven_colors_its_report() {
    let dir = fake_project(false);
    let repository = dir.path().join("repository/x/p/1");
    std::fs::create_dir_all(&repository).unwrap();
    let jar = repository.join("p-1.jar");
    std::fs::rename(archive(dir.path(), false), &jar).unwrap();
    let script = dir.path().join("mvnw");
    vlie_test_support::write_executable(
        &script,
        format!(
            "#!/bin/sh\ncase \"$1\" in help:effective-pom) ;; *) exit 0;; esac\n\
             color='\\033[36m'\ncase \" $* \" in *\" -B \"*) color='';; esac\n\
             mkdir -p .vlie\ncp effective-pom.fixture .vlie/effective-pom.xml\nprintf '\\nThe following files have been resolved:\\n   \
             x:p:jar:1:compile:{}%b -- module p\\n' \"$color\" > .vlie/dependencies.txt\n\
             exit 1\n",
            jar.display()
        ),
    )
    .unwrap();
    let options = SyncOptions::new(dir.path().to_path_buf());
    let project = sync_maven(dir.path(), &options).unwrap();
    let paths: Vec<&str> = project.jar_pool.iter().map(|d| d.path.as_str()).collect();
    assert_eq!(paths, [jar.to_str().unwrap()], "{paths:?}");
}

/// REQ-9506: `build` runs the phase on a project the records call built.
#[cfg(unix)]
#[test]
fn a_requested_build_runs_the_phase_on_a_built_project() {
    let dir = fake_project(true);
    let options = SyncOptions::new(dir.path().to_path_buf()).build();
    sync_maven(dir.path(), &options).unwrap();
    assert!(ran_test_compile(&dir), "{}", calls(&dir));
}

/// REQ-9504, REQ-9511: a source edited after the build makes the project
/// unbuilt, and so does a POM edited after it.
#[cfg(unix)]
#[test]
fn a_source_or_pom_newer_than_the_records_makes_the_project_unbuilt() {
    for edited in ["src/main/java/A.java", "pom.xml"] {
        let dir = fake_project(true);
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        std::fs::File::options()
            .write(true)
            .open(dir.path().join(edited))
            .unwrap()
            .set_modified(later)
            .unwrap();
        let options = SyncOptions::new(dir.path().to_path_buf());
        sync_maven(dir.path(), &options).unwrap();
        assert!(generated_sources(&dir), "{edited}: {}", calls(&dir));
    }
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

#[cfg(unix)]
#[test]
fn model_run_uses_process_test_sources_without_maven_test_skip() {
    let dir = fake_project(false);
    let options = SyncOptions::new(dir.path().to_path_buf());
    sync_maven(dir.path(), &options).unwrap();
    let log = calls(&dir);
    let first = log.lines().next().unwrap_or_default();
    assert!(
        first.contains("process-test-sources"),
        "model_run must invoke process-test-sources, got {first}"
    );
    assert!(
        !first.contains("-Dmaven.test.skip=true"),
        "model_run must not pass -Dmaven.test.skip=true, got {first}"
    );
    let gen_pos = first.find("process-test-sources").unwrap();
    let list_pos = first.find("dependency:list").unwrap();
    assert!(
        gen_pos < list_pos,
        "process-test-sources must precede dependency:list, got {first}"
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

/// Regression: when Maven reports module directories through a non-canonical
/// alias of the workspace root (such as a symlinked checkout), `sync_maven`
/// must retain every reactor module, match aliased reactor sibling outputs,
/// resolve dependencies for every module, and relativize existing and absent
/// Java and Kotlin source roots.
#[cfg(unix)]
#[test]
fn maven_sync_retains_modules_and_relativizes_missing_roots_through_workspace_alias() {
    use std::os::unix::fs::symlink;

    let dir = fake_project(true);
    let real_root = dir.path().canonicalize().unwrap();
    let alias_parent = tempfile::TempDir::new().unwrap();
    let alias_root = alias_parent.path().join("short-alias");
    symlink(&real_root, &alias_root).unwrap();

    // Multi-module reactor with Java and Kotlin main roots; neither module has
    // `src/test/java` or `src/test/kotlin` on disk.
    std::fs::create_dir_all(real_root.join("src/main/kotlin")).unwrap();
    std::fs::write(real_root.join("src/main/kotlin/Root.kt"), "class Root").unwrap();
    let sub_real = real_root.join("sub");
    std::fs::create_dir_all(sub_real.join("src/main/java")).unwrap();
    std::fs::create_dir_all(sub_real.join("src/main/kotlin")).unwrap();
    std::fs::write(sub_real.join("pom.xml"), "<project/>").unwrap();
    std::fs::write(sub_real.join("src/main/java/B.java"), "class B {}").unwrap();
    std::fs::write(sub_real.join("src/main/kotlin/Sub.kt"), "class Sub").unwrap();
    let jar = archive(&real_root, false);

    let alias_sub = alias_root.join("sub");
    let kotlin_project = |dir: &Path, artifact: &str| {
        let d = dir.display();
        format!(
            "<project><groupId>x</groupId><artifactId>{artifact}</artifactId>\
             <version>1</version><build><directory>{d}/target</directory>\
             <sourceDirectory>{d}/src/main/java</sourceDirectory>\
             <testSourceDirectory>{d}/src/test/java</testSourceDirectory>\
             <plugins>\
             <plugin><artifactId>maven-compiler-plugin</artifactId><executions>\
             <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>\
             <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>\
             </executions></plugin>\
             <plugin><artifactId>kotlin-maven-plugin</artifactId><executions>\
             <execution><goals><goal>compile</goal></goals>\
             <configuration><sourceDirs><sourceDir>{d}/src/main/kotlin</sourceDir></sourceDirs></configuration></execution>\
             <execution><goals><goal>test-compile</goal></goals>\
             <configuration><sourceDirs><sourceDir>{d}/src/test/kotlin</sourceDir></sourceDirs></configuration></execution>\
             </executions></plugin>\
             </plugins></build></project>"
        )
    };
    std::fs::write(
        real_root.join("effective-pom.fixture"),
        format!(
            "<projects>{}{}</projects>",
            kotlin_project(&alias_root, "root"),
            kotlin_project(&alias_sub, "sub"),
        ),
    )
    .unwrap();
    std::fs::write(
        real_root.join("deps.fixture"),
        format!(
            "\nThe following files have been resolved:\n   \
             org.apache.commons:commons-lang3:jar:3.18.0:compile:{}\n",
            jar.display()
        ),
    )
    .unwrap();
    // Submodule depends on the root reactor module via its aliased output path
    // and on the external dependency jar.
    std::fs::write(
        real_root.join("sub-deps.fixture"),
        format!(
            "\nThe following files have been resolved:\n   \
             x:root:jar:1:compile:{}/target/classes\n   \
             org.apache.commons:commons-lang3:jar:3.18.0:compile:{}\n",
            alias_root.display(),
            jar.display()
        ),
    )
    .unwrap();
    let wrapper = real_root.join("mvnw");
    vlie_test_support::write_executable(
        &wrapper,
        "#!/bin/sh\nhere=\"$(dirname \"$0\")\"\n\
         case \"$*\" in *dependency:list*) mkdir -p .vlie sub/.vlie; \
         cp \"$here/deps.fixture\" .vlie/dependencies.txt; \
         cp \"$here/sub-deps.fixture\" sub/.vlie/dependencies.txt;; esac\n\
         case \"$1\" in help:effective-pom) mkdir -p .vlie; \
         cp \"$here/effective-pom.fixture\" .vlie/effective-pom.xml;; esac\nexit 0\n",
    )
    .unwrap();

    let options = SyncOptions::new(alias_root.clone());
    sync_maven(&alias_root, &options).unwrap();
    let loaded = crate::sync::load_project_config(&alias_root)
        .unwrap()
        .expect("synced project model");
    assert_eq!(
        loaded.modules.len(),
        2,
        "aliased effective-pom paths must not drop reactor modules"
    );
    assert_eq!(loaded.modules[0].id, ":root");
    assert_eq!(loaded.modules[0].path.as_deref(), Some("."));
    assert_eq!(loaded.modules[1].id, ":sub");
    assert_eq!(loaded.modules[1].path.as_deref(), Some("sub"));
    let root_sources: Vec<(&str, Option<&str>)> = loaded.modules[0]
        .source_roots
        .iter()
        .map(|r| (r.path.as_str(), r.language.as_deref()))
        .collect();
    assert_eq!(
        root_sources,
        [
            ("src/main/java", Some("java")),
            ("src/main/kotlin", Some("kotlin")),
            ("src/test/java", Some("java")),
        ]
    );
    let sub_sources: Vec<(&str, Option<&str>)> = loaded.modules[1]
        .source_roots
        .iter()
        .map(|r| (r.path.as_str(), r.language.as_deref()))
        .collect();
    assert_eq!(
        sub_sources,
        [
            ("sub/src/main/java", Some("java")),
            ("sub/src/main/kotlin", Some("kotlin")),
            ("sub/src/test/java", Some("java")),
        ]
    );
    assert_eq!(loaded.jar_pool.len(), 1);
    assert_eq!(Path::new(&loaded.jar_pool[0].path), jar.as_path());
    assert_eq!(loaded.modules[0].dependency_refs.len(), 1);
    assert_eq!(loaded.modules[1].dependency_refs.len(), 1);
    assert!(
        loaded.modules[1]
            .module_deps
            .iter()
            .any(|d| d.id == ":root"),
        "aliased sibling target/classes must resolve as a :root module dependency, got {:?}",
        loaded.modules[1].module_deps
    );
    let sub_main = loaded.modules[1]
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .expect("sub main compilation");
    assert_eq!(
        sub_main.classpath,
        [
            ClasspathItem::Compilation {
                module: ":root".into(),
                compilation: "main".into(),
            },
            ClasspathItem::Archive { index: 0 },
        ]
    );
}

/// REQ-9518: installed reactor siblings remain module edges when Maven
/// uses a custom local repository, and external jars keep their coordinates.
#[cfg(unix)]
#[test]
fn custom_local_repository_preserves_reactor_edges_and_coordinates() {
    use std::os::unix::fs::PermissionsExt;

    let dir = fake_project(true);
    let root = dir.path().canonicalize().unwrap();
    let lib = root.join("lib");
    let app = root.join("app");
    for module in [&lib, &app] {
        std::fs::create_dir_all(module.join("src/main/java")).unwrap();
        std::fs::write(module.join("pom.xml"), "<project/>").unwrap();
        std::fs::write(module.join("src/main/java/A.java"), "class A {}").unwrap();
    }
    std::fs::write(
        root.join("effective-pom.fixture"),
        effective_pom(&[lib, app]),
    )
    .unwrap();

    let cache = tempfile::TempDir::new().unwrap();
    let repository = cache.path().canonicalize().unwrap().join("m2cache");
    let sibling = repository.join("x/lib/1/lib-1.jar");
    let external = repository.join("org/example/metrics/2.0/metrics-2.0.jar");
    let jar = archive(&root, false);
    for path in [&sibling, &external] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(&jar, path).unwrap();
    }
    std::fs::write(
        root.join("repository.fixture"),
        repository.to_str().unwrap(),
    )
    .unwrap();
    std::fs::write(
        root.join("deps.fixture"),
        format!(
            "The following files have been resolved:\n   x:lib:jar:1:compile:{}\n   \
             org.example:metrics:jar:2.0:compile:{}\n",
            sibling.display(),
            external.display(),
        ),
    )
    .unwrap();
    let wrapper = root.join("mvnw");
    std::fs::write(
        &wrapper,
        "#!/bin/sh\nhere=\"$(dirname \"$0\")\"\n\
         case \"$*\" in *dependency:list*) mkdir -p lib/.vlie app/.vlie; \
         echo none > lib/.vlie/dependencies.txt; \
         cp \"$here/deps.fixture\" app/.vlie/dependencies.txt;; esac\n\
         case \"$1\" in help:effective-pom) mkdir -p .vlie; \
         cp \"$here/effective-pom.fixture\" .vlie/effective-pom.xml;; \
         help:evaluate) cat \"$here/repository.fixture\";; esac\nexit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();

    let options = SyncOptions::new(root.clone());
    let model = sync_maven(&root, &options).unwrap();
    let app = model.modules.iter().find(|m| m.id == ":app").unwrap();
    let main = app.compilations.iter().find(|c| c.name == "main").unwrap();
    assert!(
        app.module_deps
            .iter()
            .any(|d| d.id == ":lib" && d.scope == "compile"),
        "installed sibling must be a module edge: {:?}",
        app.module_deps
    );
    assert_eq!(
        model.jar_pool.len(),
        1,
        "only the external jar belongs in the pool"
    );
    assert_eq!(model.jar_pool[0].path, external.to_str().unwrap());
    assert_eq!(model.jar_pool[0].id, "org.example:metrics:2.0");
    assert_eq!(
        main.classpath,
        [
            ClasspathItem::Compilation {
                module: ":lib".into(),
                compilation: "main".into(),
            },
            ClasspathItem::Archive { index: 0 },
        ]
    );
}

/// Regression (Windows-native): when `sync_maven` runs on a checkout whose
/// canonical path carries `\\?\` while Maven's effective POM and dependency
/// lists emit ordinary non-verbatim Windows paths, both reactor modules,
/// existing and absent Java/Kotlin roots, sibling output references, and
/// dependency JARs must be preserved and relativized cleanly.
#[cfg(windows)]
#[test]
fn windows_maven_sync_retains_modules_and_relativizes_missing_roots_with_verbatim_and_ordinary_paths()
 {
    let dir = tempfile::TempDir::new().unwrap();
    let verbatim_root = dir.path().canonicalize().unwrap();
    let ordinary_root = crate::trust::strip_verbatim_prefix(&verbatim_root);

    std::fs::write(ordinary_root.join("pom.xml"), "<project/>").unwrap();
    std::fs::create_dir_all(ordinary_root.join("src/main/java")).unwrap();
    std::fs::create_dir_all(ordinary_root.join("src/main/kotlin")).unwrap();
    std::fs::write(ordinary_root.join("src/main/java/A.java"), "class A {}").unwrap();
    std::fs::write(ordinary_root.join("src/main/kotlin/A.kt"), "class AKt").unwrap();
    let ordinary_sub = ordinary_root.join("sub");
    std::fs::create_dir_all(ordinary_sub.join("src/main/java")).unwrap();
    std::fs::create_dir_all(ordinary_sub.join("src/main/kotlin")).unwrap();
    std::fs::write(ordinary_sub.join("pom.xml"), "<project/>").unwrap();
    std::fs::write(ordinary_sub.join("src/main/java/B.java"), "class B {}").unwrap();
    std::fs::write(ordinary_sub.join("src/main/kotlin/B.kt"), "class BKt").unwrap();

    let jar = ordinary_root.join("lib.jar");
    {
        use std::io::Write;
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        writer
            .start_file(
                "META-INF/MANIFEST.MF",
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        writer.write_all(b"Manifest-Version: 1.0\n").unwrap();
        writer.finish().unwrap();
    }

    let project_xml = |dir: &Path, artifact: &str| {
        let d = dir.display();
        format!(
            "<project><groupId>x</groupId><artifactId>{artifact}</artifactId>\
             <version>1</version><build><directory>{d}\\target</directory>\
             <sourceDirectory>{d}\\src\\main\\java</sourceDirectory>\
             <testSourceDirectory>{d}\\src\\test\\java</testSourceDirectory>\
             <plugins>\
             <plugin><artifactId>maven-compiler-plugin</artifactId><executions>\
             <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>\
             <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>\
             </executions></plugin>\
             <plugin><artifactId>kotlin-maven-plugin</artifactId><executions>\
             <execution><goals><goal>compile</goal></goals>\
             <configuration><sourceDirs><sourceDir>{d}\\src\\main\\kotlin</sourceDir></sourceDirs></configuration></execution>\
             <execution><goals><goal>test-compile</goal></goals>\
             <configuration><sourceDirs><sourceDir>{d}\\src\\test\\kotlin</sourceDir></sourceDirs></configuration></execution>\
             </executions></plugin>\
             </plugins></build></project>"
        )
    };
    std::fs::write(
        ordinary_root.join("effective-pom.fixture"),
        format!(
            "<projects>{}{}</projects>",
            project_xml(&ordinary_root, "root"),
            project_xml(&ordinary_sub, "sub"),
        ),
    )
    .unwrap();
    std::fs::write(
        ordinary_root.join("deps.fixture"),
        format!(
            "\r\nThe following files have been resolved:\r\n   \
             org.apache.commons:commons-lang3:jar:3.18.0:compile:{}\r\n",
            jar.display()
        ),
    )
    .unwrap();
    std::fs::write(
        ordinary_root.join("sub-deps.fixture"),
        format!(
            "\r\nThe following files have been resolved:\r\n   \
             x:root:jar:1:compile:{}\\target\\classes\r\n   \
             org.apache.commons:commons-lang3:jar:3.18.0:compile:{}\r\n",
            ordinary_root.display(),
            jar.display()
        ),
    )
    .unwrap();
    vlie_test_support::write_executable(
        ordinary_root.join("mvnw.cmd"),
        "@echo off\r\n\
         if not exist .vlie mkdir .vlie\r\n\
         if not exist sub\\.vlie mkdir sub\\.vlie\r\n\
         copy /Y \"%~dp0effective-pom.fixture\" .vlie\\effective-pom.xml >nul\r\n\
         copy /Y \"%~dp0deps.fixture\" .vlie\\dependencies.txt >nul\r\n\
         copy /Y \"%~dp0sub-deps.fixture\" sub\\.vlie\\dependencies.txt >nul\r\n\
         exit /b 0\r\n",
    )
    .unwrap();

    let options = SyncOptions::new(verbatim_root.clone());
    sync_maven(&verbatim_root, &options).unwrap();
    for load_root in [&verbatim_root, &ordinary_root] {
        let loaded = crate::sync::load_project_config(load_root)
            .unwrap()
            .expect("synced project model");
        assert_eq!(loaded.modules.len(), 2);
        assert_eq!(loaded.modules[0].id, ":root");
        assert_eq!(loaded.modules[0].path.as_deref(), Some("."));
        assert_eq!(loaded.modules[1].id, ":sub");
        assert_eq!(loaded.modules[1].path.as_deref(), Some("sub"));
        let root_sources: Vec<(&str, Option<&str>)> = loaded.modules[0]
            .source_roots
            .iter()
            .map(|r| (r.path.as_str(), r.language.as_deref()))
            .collect();
        assert_eq!(
            root_sources,
            [
                ("src/main/java", Some("java")),
                ("src/main/kotlin", Some("kotlin")),
                ("src/test/java", Some("java")),
            ]
        );
        let sub_sources: Vec<(&str, Option<&str>)> = loaded.modules[1]
            .source_roots
            .iter()
            .map(|r| (r.path.as_str(), r.language.as_deref()))
            .collect();
        assert_eq!(
            sub_sources,
            [
                ("sub/src/main/java", Some("java")),
                ("sub/src/main/kotlin", Some("kotlin")),
                ("sub/src/test/java", Some("java")),
            ]
        );
        assert_eq!(loaded.jar_pool.len(), 1);
        assert_eq!(loaded.modules[0].dependency_refs.len(), 1);
        assert_eq!(loaded.modules[1].dependency_refs.len(), 1);
        assert!(
            loaded.modules[1]
                .module_deps
                .iter()
                .any(|d| d.id == ":root")
        );
        let sub_main = loaded.modules[1]
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .expect("sub main compilation");
        assert_eq!(
            sub_main.classpath,
            [
                ClasspathItem::Compilation {
                    module: ":root".into(),
                    compilation: "main".into(),
                },
                ClasspathItem::Archive { index: 0 },
            ]
        );
    }
}

/// `reactor_member` matches a sibling output directory across canonical vs
/// aliased/verbatim spellings for both raw and pre-resolved reactors.
#[test]
fn reactor_member_matches_aliased_and_verbatim_sibling_outputs() {
    let dir = tempfile::TempDir::new().unwrap();
    let canonical = super::super::build_inputs::resolved(dir.path());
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
    reactor[0].dir = super::super::build_inputs::resolved(&reactor[0].dir);
    reactor[0].build_dir = super::super::build_inputs::resolved(&reactor[0].build_dir);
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

#[cfg(unix)]
#[test]
fn maven_sync_keeps_kotlin_test_kapt_roots_out_of_main_compilation() {
    let dir = fake_project(true);
    let root = dir.path().canonicalize().unwrap();
    for rel in ["src/main/kotlin", "src/test/java", "src/test/kotlin"] {
        std::fs::create_dir_all(root.join(rel)).unwrap();
    }
    std::fs::write(root.join("src/main/kotlin/MainKt.kt"), "class MainKt").unwrap();
    std::fs::write(
        root.join("src/test/java/SampleTest.java"),
        "class SampleTest {}",
    )
    .unwrap();
    std::fs::write(
        root.join("src/test/kotlin/SampleTestKt.kt"),
        "class SampleTestKt",
    )
    .unwrap();

    let main_jar = archive(&root, false);
    let test_jar = root.join("test-only.jar");
    std::fs::copy(&main_jar, &test_jar).unwrap();

    let d = root.display();
    std::fs::write(
        root.join("effective-pom.fixture"),
        format!(
            "<project><groupId>x</groupId><artifactId>app</artifactId>\
             <version>1</version><build><directory>{d}/target</directory>\
             <sourceDirectory>{d}/src/main/java</sourceDirectory>\
             <testSourceDirectory>{d}/src/test/java</testSourceDirectory>\
             <plugins>\
             <plugin><artifactId>maven-compiler-plugin</artifactId><executions>\
             <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>\
             <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>\
             </executions></plugin>\
             <plugin><artifactId>kotlin-maven-plugin</artifactId><executions>\
             <execution><id>compile</id><goals><goal>compile</goal></goals>\
             <configuration><sourceDirs>\
             <sourceDir>{d}/src/main/kotlin</sourceDir>\
             <sourceDir>{d}/src/main/java</sourceDir>\
             </sourceDirs></configuration></execution>\
             <execution><id>test-kapt</id><goals><goal>test-kapt</goal></goals>\
             <configuration><sourceDirs>\
             <sourceDir>{d}/src/test/kotlin</sourceDir>\
             <sourceDir>{d}/src/test/java</sourceDir>\
             </sourceDirs></configuration></execution>\
             <execution><id>test-compile</id><goals><goal>test-compile</goal></goals>\
             <configuration><sourceDirs>\
             <sourceDir>{d}/src/test/kotlin</sourceDir>\
             <sourceDir>{d}/src/test/java</sourceDir>\
             </sourceDirs></configuration></execution>\
             </executions></plugin>\
             </plugins></build></project>"
        ),
    )
    .unwrap();
    std::fs::write(
        root.join("deps.fixture"),
        format!(
            "\nThe following files have been resolved:\n   \
             org.example:main-lib:jar:1.0:compile:{}\n   \
             org.example:test-lib:jar:1.0:test:{}\n",
            main_jar.display(),
            test_jar.display(),
        ),
    )
    .unwrap();

    let options = SyncOptions::new(root.clone());
    sync_maven(&root, &options).unwrap();
    let loaded = crate::sync::load_project_config(&root)
        .unwrap()
        .expect("synced project model");
    assert_eq!(loaded.modules.len(), 1);
    let module = &loaded.modules[0];

    let main = module
        .compilations
        .iter()
        .find(|c| c.name == "main")
        .expect("main compilation");
    let test = module
        .compilations
        .iter()
        .find(|c| c.name == "test")
        .expect("test compilation");

    assert!(
        !main
            .source_roots
            .iter()
            .any(|r| r == "src/test/java" || r == "src/test/kotlin"),
        "main compilation must not include test-kapt roots: {:?}",
        main.source_roots
    );
    assert!(main.source_roots.iter().any(|r| r == "src/main/java"));
    assert!(main.source_roots.iter().any(|r| r == "src/main/kotlin"));
    assert!(test.source_roots.iter().any(|r| r == "src/test/java"));
    assert!(test.source_roots.iter().any(|r| r == "src/test/kotlin"));

    let main_idx = loaded
        .jar_pool
        .iter()
        .position(|e| Path::new(&e.path) == main_jar.as_path())
        .expect("main jar in pool");
    let test_idx = loaded
        .jar_pool
        .iter()
        .position(|e| Path::new(&e.path) == test_jar.as_path())
        .expect("test jar in pool");
    assert_eq!(main.classpath, [ClasspathItem::Archive { index: main_idx }]);
    assert_eq!(
        test.classpath,
        [
            ClasspathItem::Compilation {
                module: module.id.clone(),
                compilation: "main".into(),
            },
            ClasspathItem::Archive { index: main_idx },
            ClasspathItem::Archive { index: test_idx },
        ]
    );
}

#[cfg(unix)]
#[test]
fn maven_sync_assigns_groovy_test_stubs_to_test_compilation() {
    for mixed in [false, true] {
        let dir = fake_project(true);
        let root = dir.path().canonicalize().unwrap();
        let test_stubs = "target/generated-sources/groovy-stubs/test";
        let main_stubs = "target/generated-sources/groovy-stubs/main";
        std::fs::create_dir_all(root.join(test_stubs)).unwrap();
        std::fs::write(
            root.join(test_stubs).join("SampleTest.java"),
            "class SampleTest { groovy.lang.MetaClass metaClass; }",
        )
        .unwrap();
        if mixed {
            std::fs::create_dir_all(root.join(main_stubs)).unwrap();
            std::fs::write(root.join(main_stubs).join("Sample.java"), "class Sample {}").unwrap();
        }
        let groovy_jar = archive(&root, false);
        let main_goals = if mixed {
            "<goal>generateStubs</goal><goal>compile</goal>"
        } else {
            ""
        };
        let pom = effective_pom(std::slice::from_ref(&root)).replace(
            "</plugins>",
            &format!(
                "<plugin><groupId>org.codehaus.gmavenplus</groupId>\
                 <artifactId>gmavenplus-plugin</artifactId><executions><execution>\
                 <goals>{main_goals}<goal>generateTestStubs</goal><goal>compileTests</goal>\
                 </goals></execution></executions></plugin></plugins>"
            ),
        );
        let scope = if mixed { "compile" } else { "test" };
        let test_jar = root.join("test-only.jar");
        std::fs::copy(&groovy_jar, &test_jar).unwrap();
        std::fs::write(root.join("effective-pom.fixture"), pom).unwrap();
        std::fs::write(
            root.join("deps.fixture"),
            format!(
                "\nThe following files have been resolved:\n   \
                 org.apache.groovy:groovy:jar:4.0.24:{scope}:{}\n   \
                 org.example:test-lib:jar:1.0:test:{}\n",
                groovy_jar.display(),
                test_jar.display(),
            ),
        )
        .unwrap();

        let options = SyncOptions::new(root.clone());
        sync_maven(&root, &options).unwrap();
        let loaded = crate::sync::load_project_config(&root)
            .unwrap()
            .expect("synced project model");
        let module = &loaded.modules[0];
        let main = module
            .compilations
            .iter()
            .find(|c| c.name == "main")
            .unwrap();
        assert!(
            !main
                .source_roots
                .iter()
                .any(|r| Path::new(test_stubs).starts_with(r)),
            "mixed={mixed}: main compilation covers Groovy test stubs: {:?}",
            main.source_roots
        );
        let test = module
            .compilations
            .iter()
            .find(|c| c.name == "test")
            .unwrap();
        assert!(
            test.source_roots.iter().any(|r| r == test_stubs),
            "mixed={mixed}: test compilation lacks Groovy test stubs: {:?}",
            test.source_roots
        );
        assert!(
            module
                .source_roots
                .iter()
                .any(|r| { r.path == test_stubs && r.kind == "test" && r.generated })
        );
        if mixed {
            assert!(main.source_roots.iter().any(|r| r == main_stubs));
        }
        let test_idx = loaded
            .jar_pool
            .iter()
            .position(|e| Path::new(&e.path) == test_jar)
            .unwrap();
        let groovy_idx = loaded
            .jar_pool
            .iter()
            .position(|e| Path::new(&e.path) == groovy_jar)
            .unwrap();
        assert!(
            test.classpath
                .contains(&ClasspathItem::Archive { index: groovy_idx })
        );
        assert!(
            test.classpath
                .contains(&ClasspathItem::Archive { index: test_idx })
        );
        assert!(
            !main
                .classpath
                .contains(&ClasspathItem::Archive { index: test_idx })
        );
        if !mixed {
            assert!(
                !main
                    .classpath
                    .contains(&ClasspathItem::Archive { index: groovy_idx })
            );
        }
    }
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
        let launcher = super::super::inspect_launcher(&root, None)
            .launcher
            .unwrap()
            .unwrap();
        let path = match launcher {
            super::super::Launcher::Wrapper { path, .. } | super::super::Launcher::System(path) => {
                path
            }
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
            let kit = super::super::capture::CaptureKit::prepare(&java_home, &options)
                .expect("capture plugin builds");
            let mut options = options.clone().build();
            options.capture = Some(kit.clone());
            let (model, log) = run(&options, "capture", Some(daemon), launcher);
            let model = model.unwrap();
            assert!(log.contains("test-compile"), "{log}");
            assert!(log.contains("-Dmaven.compiler.fork=true"), "{log}");
            let capture = super::super::capture::collect(&root, &model, &kit)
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
        vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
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
