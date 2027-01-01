// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use anyhow::Result;
    use std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        path::{Path, PathBuf},
    };
    use vlie_oracle::oracle::examples::pair::{ExampleReport, Verdict, pair};
    use vlie_oracle::oracle::examples::*;
    use vlie_oracle::oracle::{KeyMap, Level, parse::ToolDiagnostic, report::FailedRun};

    /// An example's model states that its module edges are all recorded.
    #[test]
    fn an_examples_model_states_edge_completeness() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".vlie")).unwrap();
        let options = parse_options(&[], "25");

        let config = write_project(dir.path(), dir.path(), &options, &Build::default()).unwrap();

        assert_eq!(config.module_edges_complete, Some(true));
    }

    #[test]
    fn options_keep_the_level_preview_and_lints() {
        let options = parse_options(
            &[
                "-source",
                "1.8",
                "-Xlint:-options",
                "--enable-preview",
                "-Xdoclint:all",
                "-Xmaxwarns",
                "1",
            ],
            "25",
        );
        assert_eq!(options.source, Some(8));
        assert!(options.preview);
        assert_eq!(options.disabled_lints, ["options"]);
        assert_eq!(options.option_lints, ["-Xdoclint:all"]);
        assert_eq!(
            options.javac,
            [
                "-source",
                "1.8",
                "-Xlint:-options",
                "--enable-preview",
                "-Xdoclint:all"
            ]
        );
    }

    fn example(name: &str, keys: &[&str], options: &[&str], run: &[&str]) -> Example {
        Example {
            name: name.into(),
            root: PathBuf::new(),
            sources: Vec::new(),
            declaring: Vec::new(),
            roles: BTreeMap::new(),
            keys: keys.iter().map(|k| k.to_string()).collect(),
            options: options.iter().map(|o| o.to_string()).collect(),
            run: run.iter().map(|r| r.to_string()).collect(),
        }
    }

    /// An example with a hidden `-XD` option runs, and passes the option on
    /// as a compiler argument and an option lint; only a file manager's
    /// simulated failure is skipped.
    #[test]
    fn an_example_with_a_hidden_option_runs() {
        let forced = example(
            "PreviewFilename",
            &[],
            &["-XDforcePreview", "--enable-preview"],
            &[],
        );
        assert_eq!(forced.skip_reason(), None);
        let options = parse_options(
            &["-XDfind=diamond", "-XDprocess.packages", "Unknown.Package"],
            "25",
        );
        assert_eq!(
            options.javac,
            ["-XDfind=diamond", "-XDprocess.packages", "Unknown.Package"]
        );
        assert_eq!(
            options.option_lints,
            ["-XDfind=diamond", "-XDprocess.packages"]
        );
        let file_manager = example("A", &[], &[], &["jsr199", "-filemanager", "X"]);
        assert_eq!(
            file_manager.skip_reason().as_deref(),
            Some("// run: jsr199 -filemanager X")
        );
        let plain = example("B", &[], &["-Xlint:all", "-source", "8"], &[]);
        assert_eq!(plain.skip_reason(), None);
    }

    #[cfg(unix)]
    fn scripted_example(
        source: &str,
        java: &str,
        vlie: &str,
    ) -> Result<ExampleReport, Vec<FailedRun>> {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let tool = |name: &str, body: &str| {
            let path = root.join(name);
            vlie_test_support::write_executable(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            path
        };
        fs::write(root.join("A.java"), source).unwrap();
        let mut example = example("Example", &["already.defined"], &[], &[]);
        example.root = root.clone();
        example.sources.push("A.java".into());
        let vlie = tool("vlie", vlie);
        let tools = Tools {
            jdk: &root,
            javac: root.join("javac"),
            jar: root.join("jar"),
            vlie: &vlie,
            key_map: KeyMap::from_entries(&[("already.defined", &["J05014"])], &[], &[]),
            jdk_major: "25".into(),
            java: tool("java", java),
            helper: &root.join("JavacVerdict.java"),
            capture: Err("no capture plugin".to_string()),
        };
        compare_example(&example, &tools, &root.join("work")).unwrap()
    }

    /// Each run without a verdict fails the example under its own tool's name.
    #[cfg(unix)]
    #[test]
    fn a_failed_run_is_named_by_its_own_tool() {
        let judged = "printf '%s\\t0\\t0\\tNOTE\\tvlie.verdict.parsed\\t1\\t-\\n' -";
        let crash = "echo 'startup failed' >&2; exit 1";
        for (java, vlie, tools) in [
            (crash, "exit 0", &["javac"][..]),
            (judged, crash, &["vlie"]),
            (crash, crash, &["javac", "vlie"]),
        ] {
            let failed = scripted_example("class A {}\n", java, vlie).unwrap_err();
            let named: Vec<&str> = failed.iter().map(|run| run.tool).collect();
            assert_eq!(named, tools);
            for run in failed {
                assert!(run.reason.contains("startup failed"), "{}", run.reason);
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn javac_examples_compare_and_retain_inferred_types() {
        let report = scripted_example(
            "class A { int n = 1; }\n",
            r#"for option in "$@"; do
    if [ "$option" = --vlie-types-only ]; then
        printf 'VLIE_TYPE\t{"path":"%s/A.java","start":18,"end":19,"role":"expression","type":{"kind":"primitive","name":"int","nullability":"not_null"}}\n' "$PWD"
        printf 'VLIE_TYPES_COMPLETE\n'
        exit 0
    fi
done
printf '%s\t0\t0\tNOTE\tvlie.verdict.parsed\t1\t-\n' -"#,
            r#"printf '%s\n' '[{"range":{"file":"src/A.java","start":{"line":1,"column":19},"end":{"line":1,"column":20}},"role":"expression","type":{"kind":"primitive","name":"int","nullability":"not_null"}}]' > "$VLIE_ORACLE_TYPE_RECORDS""#,
        )
        .unwrap();
        assert!(
            report.type_capture_error.is_none(),
            "{:?}",
            report.type_capture_error
        );
        assert_eq!(report.inferred_types.len(), 1);
        let types = &report.inferred_types[0];
        assert_eq!(types.file, "src/A.java");
        assert_eq!(types.comparison.equal, 1);
        assert_eq!(types.compiler_records, types.vlie_records);
    }

    #[cfg(unix)]
    #[test]
    fn javac_columns_pair_after_tabs_and_multibyte_characters() {
        let report = scripted_example(
            "class A {\n\tint x, x;\n\tint é, é;\n}\n",
            r#"printf '%s\t2\t16\tERROR\tcompiler.err.already.defined\t-\t-\n' "$PWD/A.java"
printf '%s\t3\t16\tERROR\tcompiler.err.already.defined\t-\t-\n' "$PWD/A.java"
printf '%s\t0\t0\tNOTE\tvlie.verdict.parsed\t1\t-\n' -"#,
            r#"printf '%s\n' '{"file":"src/A.java","severity":"error","code":"J05014","range":{"start":{"line":1,"character":8},"end":{"line":1,"character":9}}}' '{"file":"src/A.java","severity":"error","code":"J05014","range":{"start":{"line":2,"character":8},"end":{"line":2,"character":9}}}'
exit 1"#,
        )
        .unwrap();
        let verdicts: Vec<Verdict> = report.lines.iter().map(|line| line.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Match]);
    }

    #[test]
    fn supplementary_characters_pair_using_utf16_columns() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("A.java");
        fs::write(&path, "/*😀*/\tint y;\nf(\"😀😀\", y\n\tf(\"😀😀\", y\n").unwrap();
        let staged = [("A.java".to_string(), path.clone())];
        let text = format!(
            "{0}\t1\t13\tERROR\tcompiler.err.already.defined\t-\t-\n{0}\t2\t11\tERROR\tcompiler.err.already.defined\t-\t-\n{0}\t3\t19\tERROR\tcompiler.err.already.defined\t-\t-\n-\t0\t0\tNOTE\tvlie.verdict.parsed\t1\t-\n",
            path.display()
        );
        let (compiler, _) = parse_helper(&text, &staged).unwrap();
        let columns: Vec<u32> = compiler.iter().map(|d| d.column).collect();
        assert_eq!(columns, [12, 11, 12]);
        let report = pair(
            &example("A", &["already.defined"], &[], &[]),
            &compiler,
            &[
                diagnostic(1, 12, "J05014", Some((1, 13))),
                diagnostic(2, 11, "J05014", Some((2, 12))),
                diagnostic(3, 12, "J05014", Some((3, 13))),
            ],
            &KeyMap::from_entries(&[("already.defined", &["J05014"])], &[], &[]),
            true,
        );
        let verdicts: Vec<Verdict> = report.lines.iter().map(|line| line.verdict).collect();
        assert_eq!(verdicts, [Verdict::Match, Verdict::Match, Verdict::Match]);
    }

    fn diagnostic(line: u32, column: u32, key: &str, end: Option<(u32, u32)>) -> ToolDiagnostic {
        let mut d = ToolDiagnostic::new("A.java".into(), line, column, key.into(), Level::Error);
        d.span = end.map(|end| vlie_oracle::oracle::parse::Span {
            end,
            reported: None,
        });
        d
    }

    #[test]
    fn the_release_property_and_module_options_reach_both_tools() {
        let options = parse_options(
            &[
                "--source",
                "${jdk.version}",
                "--add-exports",
                "java.base/jdk.internal.misc=ALL-UNNAMED",
                "-processor",
                "DocCommentProcessor",
                "-proc:only",
            ],
            "25",
        );
        assert_eq!(options.source, Some(25));
        assert!(
            options
                .javac
                .windows(2)
                .any(|w| w == ["--add-exports", "java.base/jdk.internal.misc=ALL-UNNAMED"])
        );
        // The driver's comment processor gives way to javac's own doclint.
        assert!(
            !options
                .javac
                .iter()
                .any(|o| o == "-processor" || o == "-proc:only")
        );
        assert_eq!(options.option_lints, ["-Xdoclint:all/private"]);
    }

    #[test]
    fn a_helper_line_names_its_staged_file_or_has_no_position() {
        let staged = vec![("src/A.java".to_string(), PathBuf::from("/s/src/A.java"))];
        let text = "/s/src/A.java\t3\t5\tERROR\tcompiler.err.dc.bad.entity\t-\t-\n\
                    -\t-1\t-1\tWARNING\tcompiler.warn.option.obsolete.source\t-\t-\n\
                    /s/src/A.java\t4\t1\tNOTE\tcompiler.note.unchecked.filename\t-\t-\n\
                    -\t0\t0\tNOTE\tvlie.verdict.parsed\t1\t-\n";
        let (diagnostics, judged) = parse_helper(text, &staged).unwrap();
        assert!(judged);
        assert_eq!(diagnostics.len(), 2);
        assert_eq!(diagnostics[0].file, "src/A.java");
        assert_eq!(diagnostics[0].key, "compiler.err.dc.bad.entity");
        assert_eq!((diagnostics[1].file.as_str(), diagnostics[1].line), ("", 0));
    }

    #[test]
    fn a_role_directory_is_found_at_any_depth() {
        assert_eq!(
            role_of(Path::new("modulesourcepath/m/module-info.java")),
            Some(("modulesourcepath", PathBuf::from("modulesourcepath")))
        );
        assert_eq!(role_of(Path::new("p/A.java")), None);
    }

    #[test]
    fn a_file_of_comments_declares_nothing() {
        assert!(!declares("// key: compiler.err.x\n/* note */\n"));
        assert!(declares("// key: compiler.err.x\n@Deprecated class A {}\n"));
    }

    /// The driver reads `//key:` and `//options:` with no space after `//`.
    #[test]
    fn a_header_line_needs_no_space_after_the_slashes() {
        let mut example = Example {
            name: "E".into(),
            root: PathBuf::new(),
            sources: Vec::new(),
            declaring: Vec::new(),
            roles: BTreeMap::new(),
            keys: BTreeSet::new(),
            options: Vec::new(),
            run: Vec::new(),
        };
        read_header(
            "//key: compiler.err.x.y\n//options:--add-reads=a=ALL-UNNAMED\n  // run: simple\n",
            &mut example,
        );
        assert_eq!(example.keys, ["x.y".to_string()].into());
        assert_eq!(example.options, ["--add-reads=a=ALL-UNNAMED"]);
        assert_eq!(example.run, ["simple"]);
    }
}
