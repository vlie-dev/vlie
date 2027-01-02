// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use clap::Parser;
    use vlie_core::{JavaVersion, KotlinVersion, Language};
    use vlie_diagnostics::DiagnosticKind;
    use vlie_fixtures::inferred_types::{
        CompilerTypeRow, SemanticShape, SemanticType, TypeNullability, TypeRole,
    };
    use vlie_fixtures::split_multi_file_fixture;
    use vlie_oracle::jdk::{
        find_home, hex, installed_jdk, javac, local_archive, next_patch, pick_package,
        reference_jdk, unpack,
    };
    use vlie_oracle::kotlinc::{installed_version, launcher, parse_build};
    #[cfg(not(unix))]
    use vlie_oracle::oracle::examples::Example;
    use vlie_oracle::oracle::examples::pair::{pair, tally_report};
    #[cfg(unix)]
    use vlie_oracle::oracle::examples::{Example, Tools, compare_example};
    use vlie_oracle::oracle::files::{Module, Project, stage_inputs, write_project};
    use vlie_oracle::oracle::javac::{FullPathJavac, Printed, key_of, level_of, write_argfile};
    use vlie_oracle::oracle::kotlin_testdata::subjects::{plan, read_selection};
    use vlie_oracle::oracle::parse::{Level, ToolDiagnostic};
    use vlie_oracle::oracle::type_records::{
        compiler_records, configure_kotlin, configure_vlie, read_kotlin, read_vlie,
    };
    use vlie_oracle::oracle::{
        KeyMap, KotlinStdlib, OracleArgs, clear_work, diagnostics_form, lints_toml, run,
    };
    use vlie_oracle::verdict::kotlin::{Compilers, read_type_rows, type_args, type_plugin, units};

    #[derive(Parser)]
    struct OracleCli {
        #[command(flatten)]
        args: OracleArgs,
    }

    fn parse_oracle_args(args: &[&str]) -> Result<OracleArgs, clap::Error> {
        OracleCli::try_parse_from(std::iter::once("oracle").chain(args.iter().copied()))
            .map(|cli| cli.args)
    }

    #[test]
    fn oracle_args_enforces_mode_conflicts_and_requirements() {
        assert!(parse_oracle_args(&[]).is_err());
        assert!(parse_oracle_args(&["src"]).is_ok());
        assert!(parse_oracle_args(&["--isolate", "src"]).is_ok());
        assert!(parse_oracle_args(&["--project", "proj"]).is_ok());
        assert!(parse_oracle_args(&["--javac-examples", "ex"]).is_ok());
        assert!(
            parse_oracle_args(&[
                "--kotlin-testdata",
                "--suite",
                "mixed",
                "--shard",
                "1/2",
                "dir"
            ])
            .is_ok()
        );
        assert!(parse_oracle_args(&["--kotlin-testdata", "--subject-plan", "out", "dir"]).is_ok());
        assert!(
            parse_oracle_args(&["--kotlin-testdata", "--only-tests", "sel.json", "dir"]).is_ok()
        );

        for invalid in [
            &["--project", "--kotlin-testdata", "x"][..],
            &["--project", "--isolate", "x"],
            &["--javac-examples", "--project", "x"],
            &["--javac-examples", "--kotlin-testdata", "x"],
            &["--javac-examples", "--isolate", "x"],
            &["--kotlin-testdata", "--java", "/jdk", "x"],
            &[
                "--kotlin-testdata",
                "--subject-plan",
                "a",
                "--only-tests",
                "b",
                "x",
            ],
            &["--suite", "kotlin", "x"],
            &["--shard", "1/2", "x"],
            &["--subject-plan", "a", "x"],
            &["--only-tests", "b", "x"],
        ] {
            assert!(parse_oracle_args(invalid).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn oracle_run_handles_subject_plan_missing_vlie_and_multiple_example_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let testdata = dir.path().join("td");
        fs::create_dir(&testdata).unwrap();
        fs::write(testdata.join("A.kt"), "fun a() = 1\n").unwrap();
        let plan_dir = dir.path().join("plan");

        let args = parse_oracle_args(&[
            "--kotlin-testdata",
            "--subject-plan",
            plan_dir.to_str().unwrap(),
            testdata.to_str().unwrap(),
        ])
        .unwrap();
        run(&args).unwrap();
        assert!(plan_dir.join("include.json").is_file());

        let missing_vlie = parse_oracle_args(&[
            "--vlie",
            dir.path().join("no-vlie").to_str().unwrap(),
            testdata.to_str().unwrap(),
        ])
        .unwrap();
        let err = run(&missing_vlie).unwrap_err();
        assert!(format!("{err:#}").contains("no vlie binary"), "{err:#}");

        let fake_vlie = dir.path().join("vlie");
        fs::write(&fake_vlie, "").unwrap();
        let two_dirs = parse_oracle_args(&[
            "--javac-examples",
            "--vlie",
            fake_vlie.to_str().unwrap(),
            dir.path().to_str().unwrap(),
            plan_dir.to_str().unwrap(),
        ])
        .unwrap();
        let err = run(&two_dirs).unwrap_err();
        assert!(
            format!("{err:#}").contains("--javac-examples takes one directory"),
            "{err:#}"
        );
    }

    #[test]
    fn oracle_run_rejects_nonexistent_java_path() {
        const CHILD_ENV: &str = "VLIE_TEST_ORACLE_MISSING_JAVA_CHILD";
        if std::env::var_os(CHILD_ENV).is_some() {
            let dir = tempfile::tempdir().unwrap();
            let fake_vlie = dir.path().join("vlie");
            fs::write(&fake_vlie, "").unwrap();
            let target = dir.path().join("input");
            fs::create_dir(&target).unwrap();
            let missing_java = dir.path().join("no-such-jdk");

            for mode in ["--project", "--javac-examples"] {
                let args = parse_oracle_args(&[
                    mode,
                    "--vlie",
                    fake_vlie.to_str().unwrap(),
                    "--java",
                    missing_java.to_str().unwrap(),
                    target.to_str().unwrap(),
                ])
                .unwrap();
                let err = format!("{:#}", run(&args).unwrap_err());
                assert!(err.contains("has no javac"), "{mode}: {err}");
                assert!(err.contains("no-such-jdk"), "{mode}: {err}");
            }
            return;
        }

        let empty_env = tempfile::tempdir().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "oracle_modes::cases::oracle_run_rejects_nonexistent_java_path",
                "--nocapture",
            ])
            .env(CHILD_ENV, "1")
            .env_remove("JAVA_HOME")
            .env("PATH", empty_env.path())
            .env("HOME", empty_env.path())
            .env("XDG_CACHE_HOME", empty_env.path())
            .env("LOCALAPPDATA", empty_env.path())
            .env("USERPROFILE", empty_env.path())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "child failed:\nstdout:\n{stdout}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn examples_pair_and_tally_count_unjudged_diagnostics_separately() {
        let key_map = KeyMap::from_entries(
            &[
                ("illegal.argument.for.option", &["J33001"]),
                ("cant.resolve", &["J01001"]),
            ],
            &[],
            &["V99999"],
        );
        let example = Example {
            name: "OptionRejected".into(),
            root: PathBuf::new(),
            sources: vec!["A.java".into()],
            declaring: Vec::new(),
            roles: BTreeMap::new(),
            keys: BTreeSet::from(["illegal.argument.for.option".to_string()]),
            options: Vec::new(),
            run: Vec::new(),
        };
        let compiler = [ToolDiagnostic::new(
            String::new(),
            0,
            0,
            "compiler.err.illegal.argument.for.option".into(),
            Level::Error,
        )];
        let vlie = [
            // Answers the line-0 option error.
            ToolDiagnostic::new(
                ".vlie/project.json".into(),
                0,
                0,
                "J33001".into(),
                Level::Error,
            ),
            // Unrelated line-0 diagnostic stays vlie_only, not unjudged.
            ToolDiagnostic::new(String::new(), 0, 0, "J01001".into(), Level::Error),
            // File-level diagnostics on files javac never parsed go to unjudged.
            ToolDiagnostic::new("src/A.java".into(), 2, 1, "J01001".into(), Level::Error),
            ToolDiagnostic::new("src/A.java".into(), 5, 3, "J01001".into(), Level::Error),
            ToolDiagnostic::new("src/B.java".into(), 1, 1, "J01002".into(), Level::Warning),
            // Vlie-only counterpart stays in no_counterpart.
            ToolDiagnostic::new("src/A.java".into(), 3, 1, "V99999".into(), Level::Warning),
        ];

        let unjudged_report = pair(&example, &compiler, &vlie, &key_map, false);
        assert_eq!(unjudged_report.unjudged, ["J01001", "J01001", "J01002"]);
        assert_eq!(unjudged_report.vlie_only, ["J01001"]);
        assert_eq!(unjudged_report.no_counterpart, ["V99999"]);

        let tallied = tally_report(
            "27.0.1.1",
            1,
            BTreeMap::new(),
            vec![],
            vec![unjudged_report],
        );
        assert_eq!(tallied.unjudged.get("J01001"), Some(&2));
        assert_eq!(tallied.unjudged.get("J01002"), Some(&1));
        assert_eq!(tallied.unjudged.values().sum::<usize>(), 3);
        assert_eq!(tallied.vlie_only.values().sum::<usize>(), 1);

        // Contrast: when javac judged files, those file-level diagnostics count as vlie_only.
        let judged_report = pair(&example, &compiler, &vlie, &key_map, true);
        assert!(judged_report.unjudged.is_empty());
        assert_eq!(judged_report.vlie_only.len(), 4);

        #[cfg(unix)]
        {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            fs::write(root.join("A.java"), "class A { int x = y; int z = w; }\n").unwrap();
            let write_tool = |name: &str, body: &str| {
                let path = root.join(name);
                vlie_test_support::write_executable(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
                path
            };
            let fake_java = write_tool(
                "java",
                r#"for a in "$@"; do
  if [ "$a" = --vlie-types-only ]; then
    printf 'VLIE_TYPES_COMPLETE\n'
    exit 0
  fi
done
printf '%s\t-1\t-1\tERROR\tcompiler.err.illegal.argument.for.option\t-\t-\n' -
printf '%s\t0\t0\tNOTE\tvlie.verdict.parsed\t0\t-\n' -"#,
            );
            let fake_vlie = write_tool(
                "vlie",
                r#"printf '%s\n' \
  '{"file":"src/A.java","severity":"error","code":"J01001","range":{"start":{"line":0,"character":18},"end":{"line":0,"character":19}}}' \
  '{"file":"src/A.java","severity":"error","code":"J01001","range":{"start":{"line":0,"character":29},"end":{"line":0,"character":30}}}'
exit 1"#,
            );
            let mut ex = example;
            ex.root = root.clone();
            let tools = Tools {
                jdk: &root,
                javac: root.join("javac"),
                jar: root.join("jar"),
                vlie: &fake_vlie,
                key_map,
                jdk_major: "27".into(),
                java: fake_java,
                helper: &root.join("JavacVerdict.java"),
                capture: Err("no capture".into()),
            };
            let report = compare_example(&ex, &tools, &root.join("work"))
                .unwrap()
                .unwrap();
            assert_eq!(report.unjudged, ["J01001", "J01001"]);
            assert!(report.vlie_only.is_empty());
            let tallied = tally_report("27.0.1.1", 1, BTreeMap::new(), vec![], vec![report]);
            assert_eq!(tallied.unjudged.get("J01001"), Some(&2));
            assert_eq!(tallied.unjudged.values().sum::<usize>(), 2);
        }
    }

    #[test]
    fn clear_work_blocks_second_caller_until_lock_releases() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("oracle-work");
        let first_lock = clear_work(&work).unwrap();
        let sentinel = work.join("in-use");
        fs::write(&sentinel, "held").unwrap();

        let (started_tx, started_rx) = mpsc::channel();
        let (acquired_tx, acquired_rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            started_tx.send(()).unwrap();
            let _second_lock = clear_work(&work).unwrap();
            acquired_tx.send(()).unwrap();
        });

        started_rx.recv().unwrap();
        assert!(
            acquired_rx
                .recv_timeout(Duration::from_millis(100))
                .is_err(),
            "second clear_work entered while first lock was still held"
        );
        assert!(
            sentinel.is_file(),
            "work directory was cleared while first lock was still held"
        );

        drop(first_lock);
        acquired_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("second clear_work should proceed once first lock is dropped");
        handle.join().unwrap();
        assert!(
            !sentinel.exists(),
            "second clear_work should clear the work directory after acquiring the lock"
        );
    }

    #[test]
    fn diagnostics_form_and_lints_toml_follow_javac_option_rules() {
        assert_eq!(diagnostics_form(&[]), "-Xdiags:compact");
        assert_eq!(
            diagnostics_form(&["-Xdiags:compact".into()]),
            "-Xdiags:compact"
        );
        assert_eq!(
            diagnostics_form(&["-Xdiags:verbose".into()]),
            "-Xdiags:verbose"
        );
        assert_eq!(
            diagnostics_form(&["-XDrawDiagnostics".into()]),
            "-Xdiags:verbose"
        );
        assert_eq!(
            diagnostics_form(&["-XDrawDiagnostics".into(), "-Xdiags:compact".into()]),
            "-Xdiags:compact"
        );

        let doclint_code = DiagnosticKind::ALL
            .iter()
            .find(|k| k.configurable() && k.javac_lint_at(JavaVersion::LATEST) == Some("-Xdoclint"))
            .map(|k| k.code());
        if let Some(code) = doclint_code {
            let without = lints_toml(&[], &[], JavaVersion::LATEST);
            assert!(without.contains(&format!("{code} = \"off\"\n")));

            let exact = lints_toml(&[], &["-Xdoclint".into()], JavaVersion::LATEST);
            assert!(!exact.contains(&format!("{code} = \"off\"\n")));

            let with_value =
                lints_toml(&[], &["-Xdoclint:all/private".into()], JavaVersion::LATEST);
            assert!(!with_value.contains(&format!("{code} = \"off\"\n")));
        }
    }

    #[test]
    fn stage_inputs_handles_isolation_multi_inputs_language_versions_and_errors() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in");
        fs::create_dir(&input).unwrap();
        fs::write(input.join("A.java"), "class A {}\n").unwrap();
        fs::write(input.join("B.kt"), "//! language-version: 2.2\nclass B\n").unwrap();
        fs::write(input.join("Notes.txt"), "ignored\n").unwrap();

        let work_iso = dir.path().join("work-iso");
        let isolated = stage_inputs(std::slice::from_ref(&input), &work_iso, true).unwrap();
        assert_eq!(isolated.len(), 2);
        assert_ne!(isolated[0].project, isolated[1].project);
        assert!(isolated[0].java);
        assert_eq!(isolated[1].language_version, Some(KotlinVersion::V2_2));
        assert!(isolated[1].path.to_string_lossy().contains("kotlin-2.2"));

        // Invalid Kotlin language-version header fails staging.
        let bad = dir.path().join("Bad.kt");
        fs::write(&bad, "//! language-version: bad\nclass Bad\n").unwrap();
        assert!(stage_inputs(&[bad], &dir.path().join("work-bad"), false).is_err());

        // Missing input fails staging.
        assert!(stage_inputs(&[dir.path().join("missing")], &dir.path().join("w"), false).is_err());

        // write_project records stdlib dependency and Kotlin language version.
        let proj_dir = dir.path().join("proj");
        let root = proj_dir.join("kotlin-2.2");
        let stdlib = KotlinStdlib {
            kotlinc: PathBuf::from("/k/bin/kotlinc"),
            jar: PathBuf::from("/k/lib/kotlin-stdlib.jar"),
            version: "2.4.20".into(),
            annotations: None,
        };
        let project = Project {
            dir: &proj_dir,
            modules: vec![Module {
                root: &root,
                language_version: Some(KotlinVersion::V2_2),
                stdlib: Some(&stdlib),
                files: Vec::new(),
            }],
        };
        write_project(&project, "[lint]\nenabled = true\n").unwrap();
        let config = vlie_sync_dispatch::load_project_config(&proj_dir)
            .unwrap()
            .unwrap();
        assert_eq!(config.modules.len(), 1);
        assert_eq!(config.modules[0].dependencies.len(), 1);
        assert_eq!(
            config.modules[0].dependencies[0].id,
            "org.jetbrains.kotlin:kotlin-stdlib:2.4.20"
        );
        assert_eq!(
            config.modules[0]
                .compiler
                .as_ref()
                .unwrap()
                .kotlin_language_version
                .as_deref(),
            Some("2.2")
        );
    }

    #[test]
    fn javac_helpers_quote_argfiles_and_classify_keys_and_levels() {
        let dir = tempfile::tempdir().unwrap();
        let argfile = dir.path().join("sources");
        write_argfile(
            &argfile,
            &[
                PathBuf::from("/tmp/with space/A.java"),
                PathBuf::from(r#"C:\dir\quote"name.java"#),
            ],
        )
        .unwrap();
        let content = fs::read_to_string(&argfile).unwrap();
        assert_eq!(
            content,
            "\"/tmp/with space/A.java\"\n\"C:\\\\dir\\\\quote\\\"name.java\"\n"
        );

        assert_eq!(key_of("compiler.err.foo: arg"), "compiler.err.foo");
        assert_eq!(key_of("  compiler.warn.bar  "), "compiler.warn.bar");
        assert_eq!(level_of("compiler.err.foo"), Some(Level::Error));
        assert_eq!(level_of("compiler.warn.foo"), Some(Level::Warning));
        assert_eq!(level_of("compiler.note.foo"), None);
        assert_eq!(level_of("plain text"), None);

        let printed = Printed::read(
            "- compiler.err.module.not.found: m\n\
             - compiler.note.ignored: x\n\
             A.class:-:-: compiler.err.bad.class: x\n\
             B.class:-:-: compiler.note.ignored: x\n",
        );
        assert_eq!(printed.unattributed, ["compiler.err.module.not.found: m"]);
        assert_eq!(
            printed.of_class_files,
            [(Level::Error, "compiler.err.bad.class".to_string())]
        );
    }

    #[cfg(unix)]
    #[test]
    fn full_path_javac_build_and_command_handle_success_and_failure() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let ok_javac = bin.join("javac");
        vlie_test_support::write_executable(&ok_javac, "#!/bin/sh\nexit 0\n").unwrap();
        let classes = dir.path().join("classes");
        let built = FullPathJavac::build(&ok_javac, classes.clone()).unwrap();
        assert!(classes.join("FullPathJavac.java").is_file());
        let cmd = built.command();
        assert_eq!(cmd.get_program(), bin.join("java").as_os_str());
        let args: Vec<_> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(args.contains(&"-Dstdout.encoding=UTF-8".to_string()));
        assert!(args.contains(&"FullPathJavac".to_string()));

        let bad_javac = dir.path().join("bad-javac");
        vlie_test_support::write_executable(
            &bad_javac,
            "#!/bin/sh\necho 'bad javac' >&2\nexit 1\n",
        )
        .unwrap();
        let err = FullPathJavac::build(&bad_javac, dir.path().join("c2"))
            .err()
            .unwrap();
        assert!(format!("{err:#}").contains("bad javac"), "{err:#}");
    }

    #[test]
    fn type_records_maps_compiler_rows_and_validates_vlie_and_kotlin_files() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("A.java");
        fs::write(&src, "class A { String s = \"😀\"; }\n").unwrap();
        let canon = src.canonicalize().unwrap();

        let int_ty = SemanticType::new(
            SemanticShape::Primitive { name: "int".into() },
            TypeNullability::NotNull,
        );
        let rows = vec![
            CompilerTypeRow {
                path: canon.to_string_lossy().into_owned(),
                start: 0,
                end: 5,
                start_position: None,
                end_position: None,
                role: TypeRole::Expression,
                ty: int_ty.clone(),
            },
            CompilerTypeRow {
                path: dir
                    .path()
                    .join("Missing.java")
                    .to_string_lossy()
                    .into_owned(),
                start: 0,
                end: 1,
                start_position: None,
                end_position: None,
                role: TypeRole::Expression,
                ty: int_ty.clone(),
            },
        ];
        let records = compiler_records(rows, &[(src.clone(), "src/A.java".into())]).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].range.file, "src/A.java");

        assert!(compiler_records(vec![], &[(dir.path().join("NoSuch.java"), "x".into())]).is_err());

        let vlie_out = dir.path().join("vlie.json");
        let mut cmd = Command::new("vlie");
        configure_vlie(&mut cmd, &vlie_out).unwrap();
        assert!(read_vlie(&vlie_out).is_err());
        fs::write(&vlie_out, serde_json::to_vec(&records).unwrap()).unwrap();
        assert_eq!(read_vlie(&vlie_out).unwrap(), records);

        let kt_out = dir.path().join("kt.jsonl");
        let mut kt_cmd = Command::new("kotlinc");
        configure_kotlin(&mut kt_cmd, Path::new("/p.jar"), &kt_out).unwrap();
        let kt_args: Vec<_> = kt_cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(kt_args[0], "-Xplugin=/p.jar");
        assert_eq!(kt_args[1], "-P");
        assert!(kt_args[2].starts_with("plugin:vlie.types:output="));

        let row_json = serde_json::to_string(&CompilerTypeRow {
            path: canon.to_string_lossy().into_owned(),
            start: 0,
            end: 5,
            start_position: None,
            end_position: None,
            role: TypeRole::Expression,
            ty: int_ty,
        })
        .unwrap();
        fs::write(&kt_out, format!("VLIE_TYPE\t{row_json}\n")).unwrap();
        let kt_records = read_kotlin(&kt_out, &[(src, "src/A.java".into())]).unwrap();
        assert_eq!(kt_records.len(), 1);

        fs::write(&kt_out, "WRONG_PREFIX\t{}\n").unwrap();
        assert!(read_type_rows(&kt_out).is_err());
        fs::write(&kt_out, "VLIE_TYPE\t{bad\n").unwrap();
        assert!(read_type_rows(&kt_out).is_err());
    }

    #[test]
    fn subjects_plan_partitions_suites_and_read_selection_validates_manifests() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tests");
        fs::create_dir_all(root.join("a/one")).unwrap();
        fs::create_dir_all(root.join("b/two")).unwrap();
        for i in 0..10 {
            let folder = if i < 5 { "a/one" } else { "b/two" };
            fs::write(
                root.join(folder).join(format!("K{i:02}.kt")),
                "fun f() {}\n",
            )
            .unwrap();
        }
        for i in 0..3 {
            fs::write(
                root.join("a/one").join(format!("M{i}.kt")),
                "// FILE: J.java\nclass J {}\n// FILE: K.kt\nfun f() {}\n",
            )
            .unwrap();
        }
        // Non-JVM test is skipped by plan.
        fs::write(
            root.join("a/one/JsOnly.kt"),
            "// TARGET_BACKEND: JS\nfun js() {}\n",
        )
        .unwrap();

        let out = dir.path().join("plan");
        let subjects = plan(&[root], &out).unwrap();
        let kotlin_count = subjects.iter().filter(|s| s.suite == "kotlin").count();
        let mixed_count = subjects.iter().filter(|s| s.suite == "mixed").count();
        assert_eq!(kotlin_count, 8);
        assert_eq!(mixed_count, 2);
        assert!(out.join("include.json").is_file());

        let mut total = 0;
        for subject in &subjects {
            let sel = read_selection(&out.join(&subject.only)).unwrap();
            total += sel.len();
        }
        assert_eq!(total, 13);

        // Single-test suite gets 1 subject with single-folder label.
        let single_root = dir.path().join("single");
        fs::create_dir_all(single_root.join("only")).unwrap();
        fs::write(single_root.join("only/One.kt"), "fun one() {}\n").unwrap();
        let single_out = dir.path().join("single-plan");
        let single_subjects = plan(&[single_root], &single_out).unwrap();
        assert_eq!(single_subjects.len(), 1);
        assert_eq!(single_subjects[0].name, "Kotlin diagnostics: only/One.kt");

        // read_selection error paths.
        let empty = dir.path().join("empty.json");
        fs::write(&empty, "[]").unwrap();
        assert!(read_selection(&empty).is_err());

        let blank = dir.path().join("blank.json");
        fs::write(&blank, "[\"\"]").unwrap();
        assert!(read_selection(&blank).is_err());

        let dup = dir.path().join("dup.json");
        fs::write(&dup, "[\"a.kt\",\"a.kt\"]").unwrap();
        assert!(read_selection(&dup).is_err());

        let bad = dir.path().join("bad.json");
        fs::write(&bad, "not-json").unwrap();
        assert!(read_selection(&bad).is_err());
        assert!(read_selection(&dir.path().join("missing.json")).is_err());
    }

    #[test]
    fn jdk_and_kotlinc_helpers_cover_boundary_and_error_cases() {
        assert_eq!(next_patch("25.0.5").unwrap(), "25.0.6");
        assert_eq!(next_patch("26.0.2.1").unwrap(), "26.0.2.2");
        assert!(next_patch("25.0.abc").is_err());
        assert!(next_patch("25").is_err());

        // Prefix boundary: jdk-25.0.50+1 must not match 25.0.5; non-archive is ignored.
        let body = r#"[
            {"release_name": "jdk-25.0.50+1", "binaries": [{"package": {"name": "a.tar.gz", "link": "https://a", "checksum": "1"}}]},
            {"release_name": "jdk-25.0.5+1", "binaries": [{"package": {"name": "a.msi", "link": "https://b", "checksum": "2"}}]}
        ]"#;
        assert!(pick_package(body, "25.0.5").is_err());
        assert!(pick_package("not json", "25.0.5").is_err());

        let staging = tempfile::tempdir().unwrap();
        assert!(unpack("jdk.tar.xz", b"data", staging.path()).is_err());
        assert!(unpack("jdk.zip", b"not a zip", staging.path()).is_err());
        assert!(unpack("jdk.tar.gz", b"not gzip", staging.path()).is_err());

        let empty = tempfile::tempdir().unwrap();
        assert_eq!(find_home(empty.path()), None);
        let too_deep = empty.path().join("a/b/c/d/e/bin");
        fs::create_dir_all(&too_deep).unwrap();
        fs::write(javac(too_deep.parent().unwrap()), "").unwrap();
        assert_eq!(find_home(empty.path()), None);

        assert_eq!(hex(&[]), "");
        assert_eq!(hex(&[0x00, 0x0a, 0xff]), "000aff");

        for bad in ["", "only", "a:b", "a:b:c:d"] {
            assert!(local_archive(bad).is_err(), "{bad:?}");
        }

        // kotlinc helpers.
        let kdir = tempfile::tempdir().unwrap();
        assert_eq!(installed_version(kdir.path()), None);
        fs::write(kdir.path().join("build.txt"), "  2.4.21-release-12 \n").unwrap();
        assert_eq!(installed_version(kdir.path()).as_deref(), Some("2.4.21"));
        assert_eq!(parse_build("  2.3.0  "), "2.3.0");
        assert!(launcher(kdir.path()).ends_with(if cfg!(windows) {
            "bin/kotlinc.bat"
        } else {
            "bin/kotlinc"
        }));
    }

    #[cfg(unix)]
    #[test]
    fn installed_jdk_and_reference_jdk_validate_given_home() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        vlie_test_support::write_executable(bin.join("javac"), "#!/bin/sh\necho 'javac 25.0.5'\n")
            .unwrap();

        assert_eq!(
            installed_jdk(Some(dir.path()), "25.0.5").as_deref(),
            Some(dir.path())
        );
        assert_eq!(
            reference_jdk(Some(dir.path()), "25.0.5").unwrap(),
            dir.path()
        );

        let err = reference_jdk(Some(dir.path()), "99.99.99").unwrap_err();
        assert!(
            format!("{err:#}").contains("has no javac 99.99.99"),
            "{err:#}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn verdict_kotlin_type_plugin_and_units_cover_version_selection_and_error_paths() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let log = dir.path().join("plugin.log");
        let fake_java = bin.join("java");
        vlie_test_support::write_executable(
            &fake_java,
            format!(
                "#!/bin/sh\nread line\nprintf '%s\\n' \"$line\" >> {}\nprintf '\\001OK\\n'\n",
                log.display()
            ),
        )
        .unwrap();
        let fake_jar = bin.join("jar");
        vlie_test_support::write_executable(
            &fake_jar,
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"--file\" ]; then\n    shift\n    touch \"$1\"\n  fi\n  shift\ndone\n",
        )
        .unwrap();

        let helper = dir.path().join("KotlinVerdict.java");
        fs::write(&helper, "").unwrap();

        // 2.1.0 selects both legacy checker and legacy registrar, without -Xcontext-parameters.
        let home_21 = dir.path().join("k21");
        fs::create_dir(&home_21).unwrap();
        fs::write(home_21.join("build.txt"), "2.1.0\n").unwrap();
        let archive = type_plugin(&fake_java, &home_21, &helper, &dir.path().join("s21")).unwrap();
        assert!(archive.is_file());

        // 2.2.0 selects modern checker (-Xcontext-parameters) and legacy registrar.
        let home_22 = dir.path().join("k22");
        fs::create_dir(&home_22).unwrap();
        fs::write(home_22.join("build.txt"), "2.2.0\n").unwrap();
        type_plugin(&fake_java, &home_22, &helper, &dir.path().join("s22")).unwrap();

        // 2.3.0 selects modern checker and modern registrar.
        let home_23 = dir.path().join("k23");
        fs::create_dir(&home_23).unwrap();
        fs::write(home_23.join("build.txt"), "2.3.0\n").unwrap();
        type_plugin(&fake_java, &home_23, &helper, &dir.path().join("s23")).unwrap();

        let lines: Vec<String> = fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        assert_eq!(lines.len(), 3);
        assert!(!lines[0].contains("-Xcontext-parameters"));
        assert!(lines[0].contains("KotlinTypesCheckerLegacy.kt"));
        assert!(lines[0].contains("KotlinTypesRegistrarLegacy.kt"));
        assert!(lines[1].contains("-Xcontext-parameters"));
        assert!(lines[1].contains("KotlinTypesChecker.kt"));
        assert!(lines[1].contains("KotlinTypesRegistrarLegacy.kt"));
        assert!(lines[2].contains("KotlinTypesChecker.kt"));
        assert!(lines[2].contains("KotlinTypesRegistrar.kt"));

        // Missing build.txt fails type_plugin.
        let no_ver = dir.path().join("no-ver");
        fs::create_dir(&no_ver).unwrap();
        assert!(type_plugin(&fake_java, &no_ver, &helper, &dir.path().join("s0")).is_err());

        // Failed compilation and failed jar packing fail type_plugin.
        let fail_java = dir.path().join("fail-java");
        vlie_test_support::write_executable(
            &fail_java,
            "#!/bin/sh\necho 'compile err' >&2\nexit 1\n",
        )
        .unwrap();
        assert!(type_plugin(&fail_java, &home_23, &helper, &dir.path().join("sf")).is_err());

        let fail_jar_dir = dir.path().join("fj");
        fs::create_dir(&fail_jar_dir).unwrap();
        let fj_java = fail_jar_dir.join("java");
        vlie_test_support::write_executable(
            &fj_java,
            "#!/bin/sh\nread line\nprintf '\\001OK\\n'\n",
        )
        .unwrap();
        vlie_test_support::write_executable(
            fail_jar_dir.join("jar"),
            "#!/bin/sh\necho 'jar err' >&2\nexit 1\n",
        )
        .unwrap();
        assert!(type_plugin(&fj_java, &home_23, &helper, &dir.path().join("sfj")).is_err());

        // type_args formatting.
        assert_eq!(
            type_args(Path::new("/p.jar"), Path::new("/out.jsonl")),
            [
                "-Xplugin=/p.jar",
                "-P",
                "plugin:vlie.types:output=/out.jsonl"
            ]
        );

        // units() edge cases: unmarked code file, cycle, unknown dependency.
        let unmarked = split_multi_file_fixture(
            "class Loose\n// ===== file: A.kt =====\n// MODULE: a\nclass A\n// ===== file: B.kt =====\n// MODULE: b\nclass B\n",
            Language::Kotlin,
        );
        assert_eq!(units(&unmarked), None);

        let cyclic = split_multi_file_fixture(
            "// ===== file: A.kt =====\n// MODULE: a -> b\nclass A\n\
             // ===== file: B.kt =====\n// MODULE: b -> a\nclass B\n",
            Language::Kotlin,
        );
        assert_eq!(units(&cyclic), None);

        let unknown_dep = split_multi_file_fixture(
            "// ===== file: A.kt =====\n// MODULE: a -> missing\nclass A\n\
             // ===== file: B.kt =====\n// MODULE: b ->\nclass B\n",
            Language::Kotlin,
        );
        assert_eq!(units(&unknown_dep), None);

        // Compilers::new starts with 0 idle workers.
        let compilers = Compilers::new(&fake_java, &helper, dir.path());
        assert_eq!(compilers.idle_workers("2.3.0"), 0);
    }

    #[test]
    fn oracle_workspace_root_prefers_callers_checkout_from_current_dir() {
        const ENV_KEY: &str = "VLIE_TEST_ORACLE_WS_PROBE";
        if let Ok(expected) = std::env::var(ENV_KEY) {
            let found = vlie_oracle::oracle::workspace_root().expect("workspace_root");
            assert_eq!(
                found.canonicalize().unwrap(),
                PathBuf::from(&expected).canonicalize().unwrap()
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("sub/dir");
        fs::create_dir_all(dir.path().join("crates/tools/vlie-xtask")).unwrap();
        fs::write(
            dir.path().join("crates/tools/vlie-xtask/Cargo.toml"),
            "[package]\nname = \"vlie-xtask\"\n",
        )
        .unwrap();
        fs::create_dir_all(&nested).unwrap();

        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "oracle_modes::cases::oracle_workspace_root_prefers_callers_checkout_from_current_dir",
            ])
            .current_dir(&nested)
            .env(ENV_KEY, dir.path())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "stdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(stdout.contains("1 passed"), "stdout:\n{stdout}");
    }
}
