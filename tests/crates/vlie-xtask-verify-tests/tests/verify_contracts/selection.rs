// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use std::collections::BTreeSet;
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_verify::verify::graph::WorkspaceGraph;
    use vlie_xtask_verify::verify::scope::ChangeScope;
    use vlie_xtask_verify::verify::selection::*;

    fn fixture(path: &str, size: u64, diagnostics: &[&str]) -> Fixture {
        Fixture {
            path: path.to_owned(),
            size,
            diagnostics: diagnostics.iter().map(|d| (*d).to_owned()).collect(),
        }
    }

    /// Forty fixtures in each of three themes; `Typed_*` report `J08004`.
    fn fixtures() -> Vec<Fixture> {
        (0..40)
            .flat_map(|n| {
                [
                    fixture(
                        &format!("tests/diagnostics/java/08-type-compatibility/Typed_{n:02}.java"),
                        n,
                        &["J08004", "ArrayRequired"],
                    ),
                    fixture(
                        &format!("tests/diagnostics/kotlin/17-smart-casts/Cast_{n:02}.kt"),
                        n,
                        &["K17001"],
                    ),
                    fixture(
                        &format!("tests/pipeline/java/01-expressions/Valid_{n:02}.java"),
                        n,
                        &[],
                    ),
                ]
            })
            .collect()
    }

    fn chosen(files: &[&str], core: bool, diff: &str, extra: &str) -> BTreeSet<String> {
        let graph = WorkspaceGraph::new(Vec::new());
        let files = files.iter().map(|f| (*f).to_owned()).collect();
        let mut scope = ChangeScope::classify(&graph, files, true);
        scope.run_all_diagnostics = core;
        choose(&fixtures(), &scope, diff, extra)
    }

    #[test]
    fn a_changed_fixture_or_gold_runs_alone() {
        let path = "tests/diagnostics/java/08-type-compatibility/Typed_07.java";
        let expected = BTreeSet::from([path.to_owned()]);
        assert_eq!(chosen(&[path], false, "", ""), expected);
        assert_eq!(chosen(&[&format!("{path}.gold")], false, "", ""), expected);
    }

    #[test]
    fn a_named_diagnostic_runs_fixtures_that_report_it() {
        for diff in [
            "+    DiagnosticKind::ArrayRequired,",
            "-    // J08004 for a primitive",
        ] {
            let chosen = chosen(&["crates/app/vlie-lsp/src/lib.rs"], false, diff, "");
            assert_eq!(chosen.len(), PER_DIAGNOSTIC);
            assert!(chosen.iter().all(|path| path.contains("Typed_")));
        }
        let context = "     DiagnosticKind::ArrayRequired,";
        assert!(chosen(&[], false, context, "").is_empty());
        assert!(chosen(&[], false, "+++ b/ArrayRequired.rs\n--- a/J08004.rs", "").is_empty());
    }

    #[test]
    fn a_changed_module_runs_its_theme() {
        let chosen = chosen(
            &["crates/infer/vlie-inference-expressions/src/smart_casts.rs"],
            false,
            "",
            "",
        );
        assert_eq!(chosen.len(), 40);
        assert!(chosen.iter().all(|path| path.contains("17-smart-casts")));
    }

    #[test]
    fn a_core_change_samples_every_theme_and_runs_the_pipeline_tree() {
        let chosen = chosen(
            &["crates/frontend/vlie-type-model/src/lib.rs"],
            true,
            "",
            "",
        );
        assert_eq!(chosen.len(), 2 * PER_THEME + 40);
        for largest in ["Typed_39.java", "Cast_39.kt"] {
            assert!(chosen.iter().any(|path| path.ends_with(largest)));
        }
    }

    #[test]
    fn failures_from_ci_run_again_and_unknown_names_are_ignored() {
        let extra = "edit::tests/diagnostics/kotlin/17-smart-casts/Cast_01.kt\n\
                     tests/pipeline/java/01-expressions/Valid_02.java\n\
                     vlie-declaration-tests::it collector::works\n";
        assert_eq!(
            chosen(&[], false, "", extra),
            BTreeSet::from([
                "tests/diagnostics/kotlin/17-smart-casts/Cast_01.kt".to_owned(),
                "tests/pipeline/java/01-expressions/Valid_02.java".to_owned(),
            ])
        );
    }

    #[test]
    fn a_gold_lists_codes_and_names_of_its_diagnostics_only() {
        let gold = "## Source\nJ01001 Fake\n\n## Diagnostics\n  (count: 1)\n\
                    J08004    ArrayRequired   Array required.  2:52..2:56    \"b\"\n";
        assert_eq!(
            reported(gold),
            BTreeSet::from(["J08004".to_owned(), "ArrayRequired".to_owned()])
        );
    }

    #[test]
    fn a_changed_script_fixture_runs() {
        let root = Path::new("workspace");
        let mut fs = MemoryFileSystem::default();
        fs.put_directory(root.join("tests/pipeline"));
        let script = "tests/diagnostics/kotlin/16-delegation/\
                      UnnamedDelegatedProperty_script_property.kts";
        let graph = WorkspaceGraph::new(Vec::new());
        let scope = ChangeScope::classify(&graph, vec![format!("{script}.gold")], true);
        fs.put_file(root.join(script), b"val x = 1");
        fs.put_file(
            root.join(format!("{script}.gold")),
            b"## Diagnostics\nK16002 Example\n",
        );
        let chosen = select_with(root, &scope, "", "", &fs).expect("fixtures");
        assert_eq!(chosen, BTreeSet::from([script.to_owned()]));
    }

    #[test]
    fn full_pipeline_and_explicit_fixtures_survive_the_automatic_sample_cap() {
        let mut all = Vec::new();
        for n in 0..2000 {
            all.push(fixture(
                &format!("tests/pipeline/java/valid/{n:04}.java"),
                n,
                &[],
            ));
            all.push(fixture(
                &format!("tests/diagnostics/java/08-type-compatibility/{n:04}.java"),
                n,
                &[],
            ));
        }
        let mut scope = ChangeScope::classify(
            &WorkspaceGraph::new(Vec::new()),
            vec!["crates/infer/vlie-type-model/src/subtypes.rs".to_owned()],
            true,
        );
        scope.run_all_diagnostics = true;
        let explicitly_requested = "tests/diagnostics/java/08-type-compatibility/1999.java";
        let chosen = choose(&all, &scope, "", explicitly_requested);
        assert_eq!(
            chosen
                .iter()
                .filter(|path| path.starts_with("tests/pipeline/"))
                .count(),
            2000
        );
        assert!(chosen.contains(explicitly_requested));
    }

    #[test]
    fn fixture_inventory_reads_regular_sources_and_optional_gold() {
        let root = Path::new("workspace");
        let mut fs = MemoryFileSystem::default();
        fs.put_directory(root.join("tests/pipeline"));
        let path = "tests/diagnostics/java/08-type-compatibility/A.java";
        fs.put_file(root.join(path), b"class A {}");
        fs.put_file(
            root.join(format!("{path}.gold")),
            b"## Diagnostics\r\nJ08004 ArrayRequired\r\n## Next\r\nK01001 Hidden\r\n",
        );
        fs.put_file(
            root.join("tests/diagnostics/kotlin/08-type-compatibility/B.kt"),
            b"val b = 1",
        );
        fs.put_symlink(
            root.join("tests/pipeline/linked"),
            root.join("tests/diagnostics"),
        );
        let list = fixtures_with(root, &fs).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].path, path);
        assert_eq!(list[0].size, 10);
        assert_eq!(
            list[0].diagnostics,
            BTreeSet::from(["J08004".to_owned(), "ArrayRequired".to_owned()])
        );
        assert!(list[1].diagnostics.is_empty());
        assert!(reported("comment ## Diagnostics\nJ08004 Fake\n").is_empty());
    }
    #[test]
    fn every_mapped_theme_has_fixtures() {
        let root = vlie_xtask_core::workspace::workspace_root().expect("workspace root");
        let fixtures = vlie_xtask_verify::verify::selection::fixtures(&root).expect("fixtures");
        for (word, themes) in MODULE_THEMES {
            for name in *themes {
                assert!(
                    fixtures.iter().any(|f| theme(&f.path).starts_with(name)),
                    "`{word}` maps to `{name}`, which holds no fixture"
                );
            }
        }
    }
}
