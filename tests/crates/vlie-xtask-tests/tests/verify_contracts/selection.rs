// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

pub(super) mod cases {
    use std::collections::BTreeSet;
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
        let root = vlie_xtask_core::workspace::workspace_root().expect("workspace root");
        let script = "tests/diagnostics/kotlin/16-delegation/\
                      UnnamedDelegatedProperty_script_property.kts";
        let graph = WorkspaceGraph::new(Vec::new());
        let scope = ChangeScope::classify(&graph, vec![format!("{script}.gold")], true);
        let chosen = select(&root, &scope, "").expect("fixtures");
        assert_eq!(chosen, BTreeSet::from([script.to_owned()]));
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
