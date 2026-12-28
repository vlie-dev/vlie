// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `kotlinc` and `vlie check` execution on staged Kotlin
//! `testData` bundles (REQ-9701, REQ-9705, REQ-9707).

use std::collections::BTreeMap;

use vlie_common::parse_kotlin_testdata;

use super::super::super::keymap::KeyMap;
use super::super::super::report;
use super::super::StagedModule;
use super::*;

/// A diagnostic cut from `vlie check`'s list would read as compiler-only,
/// so the run asks for the whole list: the stand-in `vlie` reports its
/// finding only then.
#[cfg(unix)]
#[test]
fn a_kotlin_test_run_asks_vlie_for_every_diagnostic() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.kt");
    let vlie = dir.path().join("vlie");
    fs::write(
        &vlie,
        r#"#!/bin/sh
case "$*" in *"--limit 0"*) ;; *) exit 0 ;; esac
echo '{"file":"a.kt","severity":"error","code":"K08001","range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}}}'
"#,
    )
    .unwrap();
    fs::set_permissions(&vlie, fs::Permissions::from_mode(0o755)).unwrap();
    let test = StagedTest {
        name: "a.kt".to_string(),
        project_dir: dir.path().to_path_buf(),
        bundle: parse_kotlin_testdata("fun f() {}\n", "a.kt"),
        annotations: None,
        modules: vec![StagedModule {
            name: "main".to_string(),
            deps: Vec::new(),
            friends: Vec::new(),
            refines: Vec::new(),
            root: dir.path().to_path_buf(),
            files: vec![("a.kt".to_string(), file, Language::Kotlin)],
        }],
    };

    let found = run_vlie_test(&vlie, &test, &dir.path().join("stdlib.jar")).unwrap();
    assert_eq!(found.diagnostics.len(), 1);
}

#[test]
fn a_printed_path_names_a_staged_file_by_whole_components_only() {
    let file = |name: &str, path: &str| (name.to_string(), PathBuf::from(path), Language::Kotlin);
    let files = [file("a", "/w/src/m0/a.kt"), file("ba", "/w/src/m0/ba.kt")];
    let found = |printed: &str| find_staged_file(files.iter(), printed).map(|f| f.0.as_str());
    assert_eq!(found("/w/src/m0/a.kt"), Some("a"));
    assert_eq!(found("src/m0/ba.kt"), Some("ba"));
    assert_eq!(found("./a.kt"), Some("a"));
    assert_eq!(found("a.kt"), Some("a"));
    assert_eq!(found("c.kt"), None);
    assert_eq!(found("m0"), None);
    assert_eq!(found(""), None);

    let twins = [file("x", "/w/x/a.kt"), file("y", "/w/y/a.kt")];
    assert_eq!(find_staged_file(twins.iter(), "a.kt"), None);
    assert_eq!(
        find_staged_file(twins.iter(), "y/a.kt").map(|f| f.0.as_str()),
        Some("y")
    );
}

/// Staged one-file bundles with stand-in `kotlinc` and `vlie` tools that
/// exit as scripted.
#[cfg(unix)]
struct Scripted {
    dir: tempfile::TempDir,
    tests: Vec<StagedTest>,
    kotlinc: Vec<PathBuf>,
    vlie: Vec<PathBuf>,
}

/// A `kotlinc` body that prints `stderr`, with `$FILE` the last argument,
/// and exits with `code`.
#[cfg(unix)]
fn kotlinc_says(stderr: &str, code: i32) -> String {
    format!("for a; do FILE=$a; done\ncat >&2 <<EOF\n{stderr}\nEOF\nexit {code}")
}

#[cfg(unix)]
const KOTLINC_ERROR: &str = "$FILE:1:1: error: [TYPE_MISMATCH] mismatch";

/// A `vlie` body that prints one error on `file` and exits with `code`.
#[cfg(unix)]
fn vlie_says(file: &str, code: i32) -> String {
    format!(
        r#"echo '{{"file":"{file}","severity":"error","code":"K08001","range":{{"start":{{"line":0,"character":0}},"end":{{"line":0,"character":1}}}}}}'
exit {code}"#
    )
}

#[cfg(unix)]
impl Scripted {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            tests: Vec::new(),
            kotlinc: Vec::new(),
            vlie: Vec::new(),
        }
    }

    fn tool(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Stages bundle `name` with one Kotlin file per module, each module
    /// depending on the one before, and the given tool bodies.
    fn bundle(&mut self, name: &str, files: &[&str], kotlinc: &str, vlie: &str) {
        let project_dir = self.dir.path().join(name);
        fs::create_dir_all(&project_dir).unwrap();
        let modules = files
            .iter()
            .enumerate()
            .map(|(idx, file)| StagedModule {
                name: format!("m{idx}"),
                deps: idx
                    .checked_sub(1)
                    .map(|p| format!("m{p}"))
                    .into_iter()
                    .collect(),
                friends: Vec::new(),
                refines: Vec::new(),
                root: project_dir.clone(),
                files: vec![(
                    format!("{name}/{file}"),
                    project_dir.join(format!("m{idx}")).join(file),
                    Language::Kotlin,
                )],
            })
            .collect();
        self.tests.push(StagedTest {
            name: name.to_string(),
            bundle: parse_kotlin_testdata("fun f() {}\n", files[0]),
            modules,
            project_dir: project_dir.clone(),
            annotations: None,
        });
        self.kotlinc.push(if kotlinc.is_empty() {
            project_dir.join("no-such-kotlinc")
        } else {
            Self::tool(&project_dir, "kotlinc", kotlinc)
        });
        self.vlie.push(Self::tool(&project_dir, "vlie", vlie));
    }

    fn compare(&self) -> report::Report {
        let jar = self.dir.path().join("stdlib.jar");
        let compiler = (self.tests.iter().zip(&self.kotlinc))
            .map(|(test, tool)| run_kotlinc_test(tool, test))
            .collect();
        let analyzer = (self.tests.iter().zip(&self.vlie))
            .map(|(test, tool)| run_vlie_test(tool, test, &jar))
            .collect();
        let runs = collect_runs(&self.tests, compiler, analyzer);
        let mut report = report::compare(
            &runs.file_names,
            &runs.compiler,
            &runs.vlie,
            &KeyMap::from_entries(&[], &[], &[]),
            BTreeMap::new(),
        );
        report.failed_runs = runs.failed;
        report
    }
}

#[cfg(unix)]
#[test]
fn a_file_both_tools_accept_is_a_valid_agreeing_comparison() {
    let mut s = Scripted::new();
    s.bundle("ok", &["a.kt"], &kotlinc_says("", 0), "exit 0");
    let report = s.compare();
    assert!(report.failed_runs.is_empty());
    assert_eq!(report.summary.files_compiler_accepts, 1);
    assert_eq!(report.summary.acceptance_agree, 1);
}

#[cfg(unix)]
#[test]
fn an_ordinary_compilation_error_is_a_valid_comparison() {
    let mut s = Scripted::new();
    s.bundle(
        "both",
        &["a.kt"],
        &kotlinc_says(KOTLINC_ERROR, 1),
        &vlie_says("a.kt", 1),
    );
    s.bundle(
        "missed",
        &["a.kt"],
        &kotlinc_says(KOTLINC_ERROR, 1),
        "exit 0",
    );
    let report = s.compare();
    assert!(report.failed_runs.is_empty());
    assert_eq!(report.summary.files_compiler_accepts, 0);
    assert_eq!(report.summary.acceptance_agree, 1);
    assert_eq!(report.summary.acceptance_false_negative, 1);
}

#[cfg(unix)]
#[test]
fn failed_runs_enter_no_figure_beside_the_valid_comparisons() {
    let mut s = Scripted::new();
    // Valid: both accept, and both reject.
    s.bundle("accepted", &["a.kt"], &kotlinc_says("", 0), "exit 0");
    s.bundle(
        "rejected",
        &["a.kt"],
        &kotlinc_says(KOTLINC_ERROR, 1),
        &vlie_says("a.kt", 1),
    );
    // A valid compiler error, but the analyzer crashed after printing one.
    s.bundle(
        "analyzer-crash",
        &["a.kt"],
        &kotlinc_says(KOTLINC_ERROR, 1),
        &vlie_says("a.kt", 101),
    );
    // A crashed compiler with a valid analyzer diagnostic, which follows a
    // parsed diagnostic as on `javaInheritsPrivateKtClassDisabled.kt`.
    s.bundle(
        "compiler-crash",
        &["a.kt"],
        &kotlinc_says(&format!("{KOTLINC_ERROR}\nexception: backend failed"), 2),
        &vlie_says("a.kt", 1),
    );
    // The second module crashes after the first emitted an error.
    s.bundle(
        "late-crash",
        &["a.kt", "b.kt"],
        &format!(
            "case \"$*\" in */classes/m1*) echo 'backend exception' >&2; exit 2;; esac\n{}",
            kotlinc_says(KOTLINC_ERROR, 1)
        ),
        &vlie_says("a.kt", 1),
    );
    s.bundle("killed", &["a.kt"], "kill -9 $$", "exit 0");
    // An error exit holding only a warning has no source error.
    s.bundle(
        "warning-only",
        &["a.kt"],
        &kotlinc_says("$FILE:1:1: warning: [UNUSED_VARIABLE] unused", 1),
        &vlie_says("a.kt", 1),
    );
    // An error naming an unrelated source is no source error either.
    s.bundle(
        "unrelated",
        &["ba.kt"],
        &kotlinc_says("a.kt:1:1: error: [TYPE_MISMATCH] m", 1),
        "exit 0",
    );
    // The compiler didn't start.
    s.bundle("not-started", &["a.kt"], "", "exit 0");

    let report = s.compare();

    let failed: Vec<_> = report
        .failed_runs
        .iter()
        .map(|f| (f.bundle.as_str(), f.tool))
        .collect();
    assert_eq!(
        failed,
        [
            ("analyzer-crash", "vlie"),
            ("compiler-crash", "kotlinc"),
            ("late-crash", "kotlinc"),
            ("killed", "kotlinc"),
            ("warning-only", "kotlinc"),
            ("unrelated", "kotlinc"),
            ("not-started", "kotlinc"),
        ]
    );
    let reasons: Vec<&str> = report
        .failed_runs
        .iter()
        .map(|f| f.reason.as_str())
        .collect();
    assert!(reasons[0].contains("status 101"));
    assert!(reasons[1].contains("status 2"));
    assert!(reasons[2].contains("status 2") && reasons[2].contains("backend exception"));
    assert!(reasons[3].contains("signal"));
    assert!(reasons[4].contains("no source error"));
    assert!(reasons[5].contains("no source error"));
    assert!(reasons[6].contains("running kotlinc"));
    let json = serde_json::to_value(&report.failed_runs).unwrap();
    assert_eq!(json[0]["bundle"], "analyzer-crash");
    assert_eq!(json[0]["tool"], "vlie");

    // Only the two valid comparisons count, in every figure.
    let files: Vec<_> = report.files.iter().map(|f| f.file.as_str()).collect();
    assert_eq!(files, ["accepted/a.kt", "rejected/a.kt"]);
    let s = &report.summary;
    assert_eq!(s.files_compiler_accepts, 1);
    assert_eq!(s.acceptance_agree, 2);
    assert_eq!(s.acceptance_false_positive + s.acceptance_false_negative, 0);
    assert_eq!(s.position_paired, 1);
    assert_eq!(s.position_compiler_only, 0);
    assert_eq!(s.position_vlie_only, 0);
    assert_eq!(s.code_unmapped, 1);
    assert_eq!(s.code_match + s.code_differ, 0);
    assert_eq!(report.lines.len(), 1);
    assert_eq!(report.lines[0].file, "rejected/a.kt");
    assert_eq!(report.unmapped_keys.get("TYPE_MISMATCH"), Some(&1));
    assert_eq!(report.unmapped_keys.len(), 1);
    assert!(report.vlie_only.is_empty());
}

#[cfg(unix)]
#[test]
fn both_tools_failing_names_both_runs() {
    let mut s = Scripted::new();
    s.bundle("both", &["a.kt"], &kotlinc_says("", 2), "exit 2");
    let report = s.compare();
    let tools: Vec<_> = report.failed_runs.iter().map(|f| f.tool).collect();
    assert_eq!(tools, ["kotlinc", "vlie"]);
    assert!(report.files.is_empty());
}

#[cfg(unix)]
#[test]
fn multiplatform_unit_runs_kotlinc_once_and_maps_diagnostics_across_fragments() {
    let dir = tempfile::tempdir().unwrap();
    let project_dir = dir.path().join("kmp");
    let m0 = project_dir.join("src/m0");
    let m1 = project_dir.join("src/m1");
    fs::create_dir_all(&m0).unwrap();
    fs::create_dir_all(&m1).unwrap();
    let common_kt = m0.join("common.kt");
    let jvm_kt = m1.join("jvm.kt");
    let invocations = project_dir.join("invocations.log");
    let kotlinc = Scripted::tool(
        &project_dir,
        "kotlinc",
        &format!(
            "printf '%s\\n' \"$*\" >> {}\ncat >&2 <<EOF\n{}:1:1: error: [NO_ACTUAL_FOR_EXPECT] missing\n{}:2:1: error: [ACTUAL_WITHOUT_EXPECT] extra\nEOF\nexit 1",
            invocations.display(),
            common_kt.display(),
            jvm_kt.display(),
        ),
    );
    let test = StagedTest {
        name: "kmp.kt".to_string(),
        project_dir,
        bundle: parse_kotlin_testdata(
            "// MODULE: m1-common\n// FILE: common.kt\nexpect class A\n// MODULE: m2-jvm()()(m1-common)\n// FILE: jvm.kt\nactual class B\n",
            "kmp.kt",
        ),
        annotations: None,
        modules: vec![
            StagedModule {
                name: "m1-common".to_string(),
                deps: Vec::new(),
                friends: Vec::new(),
                refines: Vec::new(),
                root: m0,
                files: vec![("kmp.kt::common.kt".to_string(), common_kt, Language::Kotlin)],
            },
            StagedModule {
                name: "m2-jvm".to_string(),
                deps: Vec::new(),
                friends: Vec::new(),
                refines: vec!["m1-common".to_string()],
                root: m1,
                files: vec![("kmp.kt::jvm.kt".to_string(), jvm_kt, Language::Kotlin)],
            },
        ],
    };

    let run = run_kotlinc_test(&kotlinc, &test).unwrap();
    assert!(run.failure.is_none(), "{:?}", run.failure);
    let log = fs::read_to_string(&invocations).unwrap();
    assert_eq!(log.lines().count(), 1, "expected one kotlinc run: {log}");
    assert!(log.contains("-Xmulti-platform"), "{log}");
    assert!(log.contains("-Xfragments=m1-common,m2-jvm"), "{log}");
    assert!(log.contains("-Xfragment-refines=m2-jvm:m1-common"), "{log}");
    let got: Vec<(&str, u32, &str)> = run
        .diagnostics
        .iter()
        .map(|d| (d.file.as_str(), d.line, d.key.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("kmp.kt::common.kt", 1, "NO_ACTUAL_FOR_EXPECT"),
            ("kmp.kt::jvm.kt", 2, "ACTUAL_WITHOUT_EXPECT"),
        ]
    );
}

#[test]
fn kotlinc_args_put_deps_and_friends_on_cp_but_only_friends_on_friend_paths() {
    let dir = tempfile::tempdir().unwrap();
    let app_root = dir.path().join("src/app");
    let app_kt = app_root.join("App.kt");
    let dep_out = dir.path().join("classes/dep");
    let friend_out = dir.path().join("classes/friend");
    let app_out = dir.path().join("classes/app");
    let test = StagedTest {
        name: "friends.kt".to_string(),
        project_dir: dir.path().to_path_buf(),
        bundle: parse_kotlin_testdata("fun f() {}\n", "App.kt"),
        annotations: None,
        modules: vec![StagedModule {
            name: "app".to_string(),
            deps: vec!["dep".to_string()],
            friends: vec!["friend".to_string()],
            refines: Vec::new(),
            root: app_root,
            files: vec![("friends.kt::App.kt".to_string(), app_kt, Language::Kotlin)],
        }],
    };
    let units = compilation_units(&test.modules);
    assert_eq!(units.len(), 1);
    let mut prior = PriorOutputs::default();
    prior.classes.insert("dep", dep_out.clone());
    prior.classes.insert("friend", friend_out.clone());

    let args: Vec<String> = kotlinc_args_for_unit(&test, &units[0], &prior, &app_out)
        .unwrap()
        .into_iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    let cp_idx = args.iter().position(|a| a == "-cp").expect("-cp flag");
    let cp_entries: Vec<PathBuf> = std::env::split_paths(&args[cp_idx + 1]).collect();
    assert_eq!(cp_entries, vec![dep_out, friend_out.clone()]);
    assert!(
        args.contains(&format!("-Xfriend-paths={}", friend_out.display())),
        "{args:?}"
    );
    assert!(
        !args
            .iter()
            .any(|a| a.starts_with("-Xfriend-paths=") && a.contains("classes/dep")),
        "{args:?}"
    );
}

#[test]
fn compilation_units_separate_lib_and_app_kmp_components_and_chain_cp() {
    let dir = tempfile::tempdir().unwrap();
    let module = |name: &str, deps: &[&str], refines: &[&str]| StagedModule {
        name: name.to_string(),
        deps: deps.iter().map(|s| (*s).to_string()).collect(),
        friends: Vec::new(),
        refines: refines.iter().map(|s| (*s).to_string()).collect(),
        root: dir.path().join(name),
        files: vec![(
            format!("{name}.kt"),
            dir.path().join(name).join(format!("{name}.kt")),
            Language::Kotlin,
        )],
    };
    let test = StagedTest {
        name: "lib_app.kt".to_string(),
        project_dir: dir.path().to_path_buf(),
        bundle: parse_kotlin_testdata("fun f() {}\n", "lib_app.kt"),
        annotations: None,
        modules: vec![
            module("lib-common", &[], &[]),
            module("lib-platform", &[], &["lib-common"]),
            module("app-common", &["lib-common"], &[]),
            module("app-platform", &["lib-platform"], &["app-common"]),
        ],
    };

    let units = compilation_units(&test.modules);
    assert_eq!(units.len(), 2);
    let unit0_names: Vec<&str> = units[0].modules.iter().map(|m| m.name.as_str()).collect();
    let unit1_names: Vec<&str> = units[1].modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(unit0_names, vec!["lib-common", "lib-platform"]);
    assert_eq!(unit1_names, vec!["app-common", "app-platform"]);
    assert!(units[0].is_multiplatform);
    assert!(units[1].is_multiplatform);

    let lib_out = dir.path().join("classes/m0");
    let app_out = dir.path().join("classes/m1");
    let mut prior = PriorOutputs::default();
    prior.classes.insert("lib-common", lib_out.clone());
    prior.classes.insert("lib-platform", lib_out.clone());

    let args: Vec<String> = kotlinc_args_for_unit(&test, &units[1], &prior, &app_out)
        .unwrap()
        .into_iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();
    let cp_idx = args.iter().position(|a| a == "-cp").expect("-cp flag");
    let cp_entries: Vec<PathBuf> = std::env::split_paths(&args[cp_idx + 1]).collect();
    assert_eq!(cp_entries, vec![lib_out]);
    assert!(
        args.contains(&"-Xfragments=app-common,app-platform".to_string()),
        "{args:?}"
    );
    assert!(
        args.contains(&"-Xfragment-refines=app-platform:app-common".to_string()),
        "{args:?}"
    );
}

#[test]
fn compilation_units_cover_three_level_hmpp_chain_and_java_only_dep_ordering() {
    let dir = tempfile::tempdir().unwrap();
    let kt_mod = |name: &str, deps: &[&str], refines: &[&str]| StagedModule {
        name: name.to_string(),
        deps: deps.iter().map(|s| (*s).to_string()).collect(),
        friends: Vec::new(),
        refines: refines.iter().map(|s| (*s).to_string()).collect(),
        root: dir.path().join(name),
        files: vec![(
            format!("{name}.kt"),
            dir.path().join(name).join(format!("{name}.kt")),
            Language::Kotlin,
        )],
    };

    // Three-level HMPP: common <- intermediate <- main.
    let hmpp = StagedTest {
        name: "hmpp.kt".to_string(),
        project_dir: dir.path().to_path_buf(),
        bundle: parse_kotlin_testdata("fun f() {}\n", "hmpp.kt"),
        annotations: None,
        modules: vec![
            kt_mod("common", &[], &[]),
            kt_mod("intermediate", &[], &["common"]),
            kt_mod("main", &[], &["intermediate"]),
        ],
    };
    let hmpp_units = compilation_units(&hmpp.modules);
    assert_eq!(hmpp_units.len(), 1);
    assert!(hmpp_units[0].is_multiplatform);
    let hmpp_args: Vec<String> = kotlinc_args_for_unit(
        &hmpp,
        &hmpp_units[0],
        &PriorOutputs::default(),
        &dir.path().join("classes/hmpp"),
    )
    .unwrap()
    .into_iter()
    .map(|s| s.to_string_lossy().into_owned())
    .collect();
    assert!(
        hmpp_args.contains(&"-Xfragments=common,intermediate,main".to_string()),
        "{hmpp_args:?}"
    );
    assert!(
        hmpp_args.contains(&"-Xfragment-refines=intermediate:common".to_string()),
        "{hmpp_args:?}"
    );
    assert!(
        hmpp_args.contains(&"-Xfragment-refines=main:intermediate".to_string()),
        "{hmpp_args:?}"
    );

    // Interleaved Java-only dependency: m1-common, m2-jvm (Java), m3-jvm(m2-jvm)()(m1-common), m4-jvm(m3-jvm).
    let java_root = dir.path().join("m2-jvm");
    let java_dep = StagedModule {
        name: "m2-jvm".to_string(),
        deps: Vec::new(),
        friends: Vec::new(),
        refines: Vec::new(),
        root: java_root.clone(),
        files: vec![(
            "Ann.java".to_string(),
            java_root.join("Ann.java"),
            Language::Java,
        )],
    };
    let mixed = StagedTest {
        name: "mixed.kt".to_string(),
        project_dir: dir.path().to_path_buf(),
        bundle: parse_kotlin_testdata("fun f() {}\n", "mixed.kt"),
        annotations: None,
        modules: vec![
            kt_mod("m1-common", &[], &[]),
            java_dep,
            kt_mod("m3-jvm", &["m2-jvm"], &["m1-common"]),
            kt_mod("m4-jvm", &["m3-jvm"], &[]),
        ],
    };
    let units = compilation_units(&mixed.modules);
    let unit_names: Vec<Vec<&str>> = units
        .iter()
        .map(|u| u.modules.iter().map(|m| m.name.as_str()).collect())
        .collect();
    assert_eq!(
        unit_names,
        vec![vec!["m2-jvm"], vec!["m1-common", "m3-jvm"], vec!["m4-jvm"],]
    );
    let mut prior = PriorOutputs::default();
    prior.java_roots.insert("m2-jvm", java_root.clone());
    let args: Vec<String> =
        kotlinc_args_for_unit(&mixed, &units[1], &prior, &dir.path().join("classes/m1"))
            .unwrap()
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
    assert!(
        args.contains(&format!("-Xjava-source-roots={}", java_root.display())),
        "{args:?}"
    );
}
