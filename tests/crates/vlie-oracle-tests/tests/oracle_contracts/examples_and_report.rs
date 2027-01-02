// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::{Path, PathBuf};

    use vlie_fixtures::inferred_types::{
        SemanticShape, SemanticType, TypeNullability, TypePosition, TypeRecord, TypeRole,
        TypeSourceRange,
    };
    use vlie_oracle::oracle::KeyMap;
    use vlie_oracle::oracle::examples::pair::{Verdict, pair, tally_report};
    use vlie_oracle::oracle::examples::{
        Build, Example, Tools, compare_example, declares, parse_helper, parse_options, read_header,
        role_of, write_project,
    };
    use vlie_oracle::oracle::parse::{
        Level, Related, Span, ToolDiagnostic, parse_javac_line, parse_kotlinc_line, parse_vlie_line,
    };
    use vlie_oracle::oracle::report::{
        FailedRun, KeyCounts, LevelVerdict, Unplaced, compare, compare_file_types, count, left_out,
        print_failed_runs, print_summary, write_json_report,
    };
    use vlie_oracle::oracle::staged::StagedPaths;
    use vlie_sync_dispatch::sync::JavaModulePlacement;

    fn make_example(name: &str, root: PathBuf) -> Example {
        Example {
            name: name.into(),
            root,
            sources: Vec::new(),
            declaring: Vec::new(),
            roles: BTreeMap::new(),
            keys: BTreeSet::new(),
            options: Vec::new(),
            run: Vec::new(),
        }
    }

    #[test]
    fn examples_parse_options_covers_all_flag_families() {
        let opts = parse_options(
            &[
                "--release",
                "${jdk.version}",
                "-Xmaxerrs",
                "5",
                "-processor",
                "DocCommentProcessor,CustomProc",
                "-proc:only",
                "--add-modules",
                "java.xml",
                "--add-reads",
                "m=ALL-UNNAMED",
                "--add-opens",
                "java.base/java.lang=ALL-UNNAMED",
                "--limit-modules",
                "java.base",
                "-Xlint:all,-deprecation,-unchecked",
                "-Werror",
                "-encoding",
                "UTF-8",
            ],
            "25",
        );
        assert_eq!(opts.release, Some(25));
        assert_eq!(opts.disabled_lints, ["deprecation", "unchecked"]);
        assert_eq!(opts.option_lints, ["-Xdoclint:all/private"]);
        assert!(
            opts.javac
                .windows(2)
                .any(|w| w == ["-processor", "CustomProc"])
        );
        assert!(!opts.javac.iter().any(|o| o == "-proc:only"));
        assert!(!opts.javac.iter().any(|o| o == "-Xmaxerrs"));
        assert!(
            opts.javac
                .windows(2)
                .any(|w| w == ["--add-modules", "java.xml"])
        );
        assert!(
            opts.javac
                .windows(2)
                .any(|w| w == ["--limit-modules", "java.base"])
        );
        assert!(opts.javac.windows(2).any(|w| w == ["-encoding", "UTF-8"]));
        assert!(opts.javac.contains(&"-Werror".to_string()));

        // Invalid jdk_major falls back to LATEST.
        let fallback = parse_options(&[], "not-a-number");
        assert_eq!(fallback.compiler, vlie_core::JavaVersion::LATEST);
    }

    #[test]
    fn examples_role_of_read_header_declares_and_parse_helper_cover_edge_cases() {
        for role in [
            "processors",
            "sourcepath",
            "modulesourcepath",
            "patchmodule",
            "additional",
            "modulepath",
            "classpath",
        ] {
            let rel = PathBuf::from(format!("nested/{role}/pkg/A.java"));
            assert_eq!(
                role_of(&rel),
                Some((role, PathBuf::from(format!("nested/{role}"))))
            );
        }
        assert_eq!(role_of(Path::new("A.java")), None);

        let mut ex = make_example("Header", PathBuf::new());
        read_header(
            "// key: compiler.err.error\n\
             // key: compiler.warn.warning\n\
             // key: compiler.warn.lintOption\n\
             // key: compiler.warn.raw.class.use\n\
             // key: compiler.note.ignored\n\
             // options: -source 8\n\
             // options: --release 17\n\
             // run: simple\n",
            &mut ex,
        );
        assert_eq!(ex.keys, ["raw.class.use".to_string()].into());
        assert_eq!(ex.options, ["--release", "17"]);
        assert_eq!(ex.run, ["simple"]);

        assert!(!declares(""));
        assert!(!declares("   \n// comment\n/* block */\n@123\n"));
        assert!(declares("  @SuppressWarnings(\"all\")\n"));
        assert!(declares("  class A {}\n"));

        // parse_helper edge cases.
        let staged = vec![("src/A.java".to_string(), PathBuf::from("/w/A.java"))];
        let text = "processor stdout without tabs\n\
                    /w/A.java\t2\t4\tMANDATORY_WARNING\tcompiler.warn.dep\tcompiler.misc.f\tkindname.method\n\
                    -\t0\t0\tNOTE\tvlie.verdict.parsed\t0\t-\n";
        let (diags, judged) = parse_helper(text, &staged).unwrap();
        assert!(!judged);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].level, Level::Warning);
        assert_eq!(diags[0].fragment.as_deref(), Some("compiler.misc.f"));
        assert_eq!(diags[0].kind.as_deref(), Some("method"));

        assert!(parse_helper("a\tb\tc\n", &staged).is_err());
        assert!(parse_helper("/w/A.java\t1\t1\tERROR\tcompiler.err.x\t-\t-\n", &staged).is_err());
    }

    #[test]
    fn examples_write_project_wires_source_modules_patch_roots_and_module_path() {
        let dir = tempfile::tempdir().unwrap();
        let stage = dir.path().join("src");
        let mod_a = dir.path().join("roles/modulesourcepath/a");
        let mod_b = dir.path().join("roles/modulesourcepath/b");
        let patch = dir.path().join("roles/patchmodule/java.base");
        let build = Build {
            class_path: vec![],
            module_path: vec![dir.path().join("out/modulepath")],
            javac_args: vec![
                "-sourcepath".into(),
                dir.path().join("sp").to_string_lossy().into_owned(),
            ],
            files: vec![],
            dependencies: vec![dir.path().join("out/classpath")],
            source_modules: vec![
                (
                    "a".into(),
                    mod_a,
                    Some(JavaModulePlacement::SourcePath { name: "a".into() }),
                ),
                (
                    "b".into(),
                    mod_b,
                    Some(JavaModulePlacement::SourcePath { name: "b".into() }),
                ),
            ],
            patch_roots: vec![patch],
            failure: None,
        };
        let options = parse_options(&["--release", "21", "-Xlint:-rawtypes"], "25");
        let config = write_project(dir.path(), &stage, &options, &build).unwrap();
        assert_eq!(config.modules.len(), 3);
        assert_eq!(config.modules[0].source_roots.len(), 2);
        assert_eq!(config.modules[0].module_deps.len(), 2);
        assert_eq!(config.modules[1].module_deps.len(), 1);
        assert_eq!(config.modules[1].module_deps[0].id, ":b");
        let args = &config.modules[0]
            .compiler
            .as_ref()
            .unwrap()
            .java_compiler_args;
        assert!(args.contains(&"--module-path".to_string()));
        assert!(args.contains(&"-sourcepath".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn compare_example_exercises_roles_check_errors_and_type_capture_failures() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let tool = |name: &str, body: &str| {
            let path = root.join(name);
            vlie_test_support::write_executable(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            path
        };

        // Write files for all role directories (automatic modulepath, classpath, additional,
        // sourcepath, modulesourcepath, patchmodule).
        for (rel, content) in [
            ("Main.java", "class Main {}\n"),
            ("modulepath/auto/A.java", "class A {}\n"),
            ("classpath/C.java", "class C {}\n"),
            ("additional/D.java", "class D {}\n"),
            ("sourcepath/S.java", "class S {}\n"),
            ("modulesourcepath/m/module-info.java", "module m {}\n"),
            ("patchmodule/java.base/P.java", "class P {}\n"),
        ] {
            let p = root.join("ex").join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, content).unwrap();
        }
        let mut ex = make_example("AllRoles", root.join("ex"));
        ex.sources.push("Main.java".into());
        ex.declaring.push("Main.java".into());
        ex.roles.insert(
            "modulepath",
            ("modulepath".into(), vec!["modulepath/auto/A.java".into()]),
        );
        ex.roles.insert(
            "classpath",
            ("classpath".into(), vec!["classpath/C.java".into()]),
        );
        ex.roles.insert(
            "additional",
            ("additional".into(), vec!["additional/D.java".into()]),
        );
        ex.roles.insert(
            "sourcepath",
            ("sourcepath".into(), vec!["sourcepath/S.java".into()]),
        );
        ex.roles.insert(
            "modulesourcepath",
            (
                "modulesourcepath".into(),
                vec!["modulesourcepath/m/module-info.java".into()],
            ),
        );
        ex.roles.insert(
            "patchmodule",
            (
                "patchmodule".into(),
                vec!["patchmodule/java.base/P.java".into()],
            ),
        );

        let fake_javac = tool("javac", "exit 0");
        let fake_jar = tool(
            "jar",
            "while [ $# -gt 0 ]; do if [ \"$1\" = --file ]; then shift; touch \"$1\"; fi; shift; done",
        );
        let fake_java = tool(
            "java",
            r#"for a in "$@"; do
  if [ "$a" = --vlie-types-only ]; then
    printf 'VLIE_TYPES_COMPLETE\n'
    exit 0
  fi
done
printf '%s\t0\t0\tNOTE\tvlie.verdict.parsed\t1\t-\n' -"#,
        );
        // Vlie writes invalid type JSON (to exercise type_capture_error) and an unplaced diagnostic.
        let fake_vlie = tool(
            "vlie",
            r#"printf 'not-valid-json' > "$VLIE_ORACLE_TYPE_RECORDS"
printf '%s\n' '{"file":"/outside/X.java","severity":"warning","code":"J00001","range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}}}'
exit 0"#,
        );
        let tools = Tools {
            jdk: &root,
            javac: fake_javac.clone(),
            jar: fake_jar.clone(),
            vlie: &fake_vlie,
            key_map: KeyMap::from_entries(&[], &[], &[]),
            jdk_major: "25".into(),
            java: fake_java.clone(),
            helper: &root.join("JavacVerdict.java"),
            capture: Err("no capture".into()),
        };
        let report = compare_example(&ex, &tools, &root.join("work1"))
            .unwrap()
            .unwrap();
        assert_eq!(report.unplaced, ["J00001"]);
        assert!(report.type_capture_error.is_some());

        // Exercise oracle/check.rs error paths via compare_example:
        // 1. vlie exits with status 1 and prints no error.
        let vlie_exit1_no_err = tool("vlie-exit1", "exit 1");
        let mut simple = make_example("CheckErr", root.join("ex"));
        simple.sources.push("Main.java".into());
        let helper_path = root.join("JavacVerdict.java");
        let tools_e1 = Tools {
            jdk: &root,
            javac: fake_javac,
            jar: fake_jar,
            vlie: &vlie_exit1_no_err,
            key_map: KeyMap::from_entries(&[], &[], &[]),
            jdk_major: "25".into(),
            java: fake_java,
            helper: &helper_path,
            capture: Err("no capture".into()),
        };
        let failed = compare_example(&simple, &tools_e1, &root.join("work2"))
            .unwrap()
            .unwrap_err();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].tool, "vlie");
        assert!(
            failed[0]
                .reason
                .contains("exited with status 1 and printed no error")
        );

        // 2. vlie exits with abnormal status 2.
        let vlie_exit2 = tool("vlie-exit2", "echo 'crash msg' >&2; exit 2");
        let tools_e2 = Tools {
            vlie: &vlie_exit2,
            ..tools_e1
        };
        let failed = compare_example(&simple, &tools_e2, &root.join("work3"))
            .unwrap()
            .unwrap_err();
        assert!(failed[0].reason.contains("exited with status 2"));
        assert!(failed[0].reason.contains("crash msg"));

        // 3. vlie prints garbage stdout.
        let vlie_garbage = tool("vlie-garbage", "echo 'not json at all'; exit 0");
        let tools_g = Tools {
            vlie: &vlie_garbage,
            ..tools_e2
        };
        let failed = compare_example(&simple, &tools_g, &root.join("work4"))
            .unwrap()
            .unwrap_err();
        assert!(failed[0].reason.contains("printed no diagnostic"));
    }

    #[test]
    fn report_compare_handles_level_verdicts_related_vlie_only_types_and_io() {
        assert_eq!(
            LevelVerdict::compare(Level::Error, Level::Error),
            LevelVerdict::Agree
        );
        assert_eq!(
            LevelVerdict::compare(Level::Warning, Level::Warning),
            LevelVerdict::Agree
        );
        assert_eq!(
            LevelVerdict::compare(Level::Warning, Level::Error),
            LevelVerdict::FalsePositive
        );
        assert_eq!(
            LevelVerdict::compare(Level::Error, Level::Warning),
            LevelVerdict::FalseNegative
        );

        let key_map = KeyMap::from_entries(
            &[
                ("possible.this.escape", &["J24011"]),
                ("possible.this.escape.location", &["J24011"]),
                ("raw.class.use", &["J24001"]),
                ("cant.resolve", &["J01001"]),
            ],
            &[],
            &["V99999"],
        );
        let mut primary =
            ToolDiagnostic::new("A.java".into(), 2, 1, "J24011".into(), Level::Warning);
        primary.related.push(Related {
            file: "A.java".into(),
            start: (5, 1),
            end: (6, 5),
        });
        let report = compare(
            &["A.java".into(), "Clean.java".into()],
            &[
                ToolDiagnostic::new(
                    "A.java".into(),
                    2,
                    1,
                    "compiler.warn.possible.this.escape".into(),
                    Level::Warning,
                ),
                ToolDiagnostic::new(
                    "A.java".into(),
                    5,
                    3,
                    "compiler.warn.possible.this.escape.location".into(),
                    Level::Warning,
                ),
                // Warning-only compiler line with matching warning + Vlie error => FalsePositive.
                ToolDiagnostic::new(
                    "A.java".into(),
                    10,
                    1,
                    "compiler.warn.raw.class.use".into(),
                    Level::Warning,
                ),
                // Outside-comparison key excluded.
                ToolDiagnostic::new(
                    "A.java".into(),
                    11,
                    1,
                    "compiler.warn.incubating.modules".into(),
                    Level::Warning,
                ),
                // Unmapped compiler key on line 12.
                ToolDiagnostic::new(
                    "A.java".into(),
                    12,
                    1,
                    "compiler.err.unknown.key".into(),
                    Level::Error,
                ),
            ],
            &[
                primary,
                ToolDiagnostic::new("A.java".into(), 10, 1, "J24001".into(), Level::Warning),
                ToolDiagnostic::new("A.java".into(), 10, 2, "J01001".into(), Level::Error),
                ToolDiagnostic::new("A.java".into(), 12, 1, "J01001".into(), Level::Warning),
                ToolDiagnostic::new("A.java".into(), 15, 1, "V99999".into(), Level::Warning),
                ToolDiagnostic::new("A.java".into(), 15, 1, "V99999".into(), Level::Warning),
            ],
            &key_map,
            BTreeMap::from([("javac".into(), "25.0.5".into())]),
        );

        assert_eq!(report.summary.files_compiler_accepts, 1);
        assert_eq!(report.summary.acceptance_agree, 2);
        assert_eq!(report.summary.code_match, 3);
        assert_eq!(report.summary.code_unmapped, 1);
        assert_eq!(report.summary.level_agree, 2);
        assert_eq!(report.summary.level_false_positive, 1);
        assert_eq!(report.summary.level_false_negative, 1);
        assert_eq!(
            report.outside_comparison["compiler.warn.incubating.modules"],
            1
        );
        assert_eq!(report.unmapped_keys["compiler.err.unknown.key"], 1);
        assert_eq!(report.vlie_only.len(), 1);

        let mut unplaced = Unplaced::default();
        count(&mut unplaced.compiler, "c".into());
        count(&mut unplaced.vlie, "v".into());
        count(&mut unplaced.vlie, "v".into());
        let mut outside = KeyCounts::new();
        count(&mut outside, "o".into());
        assert_eq!(
            left_out(&unplaced, &outside),
            "1 compiler and 2 Vlie diagnostic(s) naming no compared file, 1 with a key outside the comparison"
        );

        // compare_file_types deduplicates and keeps empty rows for files with no records.
        let rec = TypeRecord {
            range: TypeSourceRange {
                file: "A.java".into(),
                start: TypePosition { line: 1, column: 1 },
                end: TypePosition { line: 1, column: 2 },
            },
            role: TypeRole::Expression,
            ty: SemanticType::new(
                SemanticShape::Primitive { name: "int".into() },
                TypeNullability::NotNull,
            ),
        };
        let types = compare_file_types(
            &["A.java".into(), "Empty.java".into()],
            vec![rec.clone(), rec.clone()],
            vec![rec],
        );
        assert_eq!(types.len(), 2);
        assert_eq!(types[0].comparison.equal, 1);
        assert_eq!(types[0].compiler_records.len(), 1);
        assert_eq!(types[1].comparison.compared, 0);

        // write_json_report creates nested parent directories.
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("nested/report.json");
        write_json_report(&out, &report).unwrap();
        assert!(out.is_file());

        // Exercise console summary printers without panic.
        print_summary(&report);
        print_failed_runs(&[FailedRun {
            bundle: "A.java".into(),
            tool: "javac",
            reason: "failed".into(),
        }]);

        // Exercise tally_report over paired example reports.
        let ex = make_example("Ex", PathBuf::new());
        let mut d = ToolDiagnostic::new("A.java".into(), 1, 1, "J01001".into(), Level::Error);
        d.span = Some(Span {
            end: (1, 5),
            reported: None,
        });
        let ex_rep = pair(
            &ex,
            &[ToolDiagnostic::new(
                "A.java".into(),
                1,
                1,
                "compiler.err.cant.resolve".into(),
                Level::Error,
            )],
            &[d],
            &key_map,
            true,
        );
        let tallied = tally_report("25.0.5", 1, BTreeMap::new(), vec![], vec![ex_rep]);
        assert_eq!(tallied.keys["cant.resolve"].verdicts[&Verdict::Match], 1);
        assert_eq!(tallied.level_agree, 1);
    }

    #[test]
    fn parser_and_staged_path_invariants_hold_across_generated_cases() {
        for (line, col, kind) in [
            (1u32, 1u32, "variable"),
            (42, 100, "method"),
            (999, 7, "class"),
        ] {
            let formatted = format!(
                "/p/sub/File.java:{line}:{col}: compiler.err.cant.resolve: kindname.{kind}, foo, (compiler.misc.location: kindname.class, X, null)"
            );
            let parsed = parse_javac_line(&formatted).unwrap();
            assert_eq!((parsed.line, parsed.column), (line, col));
            assert_eq!(parsed.kind.as_deref(), Some(kind));
            assert_eq!(parsed.fragment.as_deref(), Some("compiler.misc.location"));
            assert_eq!(parsed.level, Level::Error);

            let kt_line = format!("src/File.kt:{line}:{col}: error: [UNRESOLVED_REFERENCE] msg");
            let kt = parse_kotlinc_line(&kt_line).unwrap();
            assert_eq!((kt.line, kt.column), (line, col));
            assert_eq!(kt.key, "UNRESOLVED_REFERENCE");

            let vlie_json = format!(
                r#"{{"file":"src/File.kt","severity":"error","code":"K01001","range":{{"start":{{"line":{},"character":{}}},"end":{{"line":{},"character":{}}}}}}}"#,
                line - 1,
                col - 1,
                line - 1,
                col
            );
            let vlie = parse_vlie_line(&vlie_json).unwrap().unwrap();
            assert_eq!((vlie.line, vlie.column), (line, col));
            assert!(vlie.marks((line, col)));
            assert!(!vlie.marks((line, col + 1)));
        }

        // Compilation-level Vlie diagnostic maps to line 0, column 0 and keeps module.
        let module_diag = r#"{"file":"","severity":"warning","code":"J99001","module":":app","range":{"start":{"line":0,"character":0},"end":{"line":0,"character":0}}}"#;
        let parsed = parse_vlie_line(module_diag).unwrap().unwrap();
        assert_eq!((parsed.line, parsed.column), (0, 0));
        assert_eq!(parsed.module.as_deref(), Some(":app"));

        // StagedPaths resolves Windows-style separators identically to POSIX separators.
        let staged = StagedPaths::new(
            PathBuf::from("/work"),
            [(Path::new("/work/src/pkg/A.java"), 7usize)],
        );
        assert_eq!(staged.find(r"src\pkg\A.java"), Some(7));
        assert_eq!(staged.find("pkg/A.java"), Some(7));
    }
}
