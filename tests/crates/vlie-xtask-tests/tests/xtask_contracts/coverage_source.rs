// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::Path;
    use vlie_xtask::ci::coverage::model::Files;
    use vlie_xtask::ci::coverage::source::*;

    fn write(root: &Path, path: &str, text: &str) {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        std::fs::write(path, text).expect("a file");
    }

    fn files(paths: &[&str], lines: &[u32]) -> Files {
        paths
            .iter()
            .map(|path| {
                let mut coverage = vlie_xtask::ci::coverage::model::FileCoverage::default();
                for &line in lines {
                    coverage.lines.add(line, true);
                }
                ((*path).to_owned(), coverage)
            })
            .collect()
    }

    #[test]
    fn test_code_and_listed_files_are_not_counted() {
        let checkout = tempfile::tempdir().expect("a folder");
        let root = checkout.path();
        write(
            root,
            EXCLUSIONS,
            "[[exclude]]\npath = '/generated\\.rs$'\nreason = \"generated\"\n",
        );
        write(
            root,
            "crates/a/src/lib.rs",
            "mod generated;\nmod model;\nfn product() {}\n\
             #[cfg(test)]\nmod tests {\n    fn helper() {}\n}\n\
             #[cfg(all(test, unix))]\n#[path = \"elsewhere.rs\"]\nmod more;\n\
             #[cfg(any(test, windows))]\nfn both() {}\n",
        );
        write(root, "crates/a/src/generated.rs", "fn table() {}\n");
        write(
            root,
            "crates/a/src/model.rs",
            "#[cfg(test)]\nmod tests;\n#[test]\nfn check() {}\n",
        );
        write(root, "crates/a/src/model/tests.rs", "fn helper() {}\n");
        write(root, "crates/a/src/elsewhere.rs", "fn helper() {}\n");
        let counted = Counted::read(root, &["crates/a"]).expect("the sources");
        let paths = [
            "crates/a/src/elsewhere.rs",
            "crates/a/src/generated.rs",
            "crates/a/src/lib.rs",
            "crates/a/src/model/tests.rs",
        ];
        let mut found = files(&paths, &[3, 5, 6, 7, 12]);
        counted.filter(&mut found);
        assert_eq!(found.keys().collect::<Vec<_>>(), ["crates/a/src/lib.rs"]);
        let lines: Vec<_> = found["crates/a/src/lib.rs"].lines.all.iter().collect();
        assert_eq!(lines, [&3, &12]);
        assert!(counted.has_code("crates/a/"));
    }

    #[test]
    fn an_entry_without_a_reason_is_refused() {
        let checkout = tempfile::tempdir().expect("a folder");
        let root = checkout.path();
        write(root, EXCLUSIONS, "[[exclude]]\npath = 'a'\nreason = ' '\n");
        assert!(Counted::read(root, &[]).is_err());
    }

    /// Every entry of the repository's list leaves something out.
    #[test]
    fn the_list_of_the_repository_has_no_stale_entry() {
        let root = vlie_xtask_core::workspace::workspace_root().expect("the root");
        let counted = Counted::read(&root, &[]).expect("the list");
        let tracked = vlie_xtask_core::workspace::git(&root, ["ls-files"]).expect("the files");
        let tracked = String::from_utf8(tracked).expect("UTF-8 paths");
        for entry in counted.exclusions() {
            assert!(
                tracked.lines().any(|path| entry.is_match(path)),
                "{entry} matches no file"
            );
        }
    }

    /// Every module of every crate of the repository can be read.
    #[test]
    fn the_sources_of_the_repository_are_read() {
        let root = vlie_xtask_core::workspace::workspace_root().expect("the root");
        let graph =
            vlie_xtask_verify::verify::graph::WorkspaceGraph::load(&root).expect("the manifests");
        let crates: Vec<_> = graph.crate_dirs().map(|(dir, _)| dir).collect();
        let counted = Counted::read(&root, &crates).expect("the sources");
        assert!(counted.has_code("crates/tools/vlie-xtask/"));
        // Shared test fixtures are excluded and the actual report implementation
        // remains counted. Synthetic fixtures above cover cfg(test) modules.
        assert!(counted.excluded("crates/base/vlie-salsa/src/test_db.rs"));
        assert!(!counted.excluded("crates/tools/vlie-xtask-core/src/report.rs"));
    }

    /// The module files are found from the checkout, not from the working
    /// directory, and every form of item can be for tests alone.
    #[test]
    fn modules_and_test_items_of_every_form_are_found() {
        let checkout = tempfile::tempdir().expect("a folder");
        let root = checkout.path();
        write(root, EXCLUSIONS, "exclude = []\n");
        write(
            root,
            "crates/a/src/lib.rs",
            "mod flat;\nmod nested;\n\
             #[cfg(test)]\nstruct Probe;\n\
             struct S;\nimpl S {\n    #[cfg(test)]\n    const N: u8 = 0;\n}\n\
             fn product() {\n    #[cfg(test)]\n    probe();\n    work();\n}\n\
             trait T {\n    fn provided(&self) {}\n}\n",
        );
        write(root, "crates/a/src/flat.rs", "#[test]\nfn t() {}\n");
        write(root, "crates/a/src/nested/mod.rs", "mod inner;\n");
        write(
            root,
            "crates/a/src/nested/inner.rs",
            "pub fn f() {\n    g();\n}\n",
        );
        let counted = Counted::read(root, &["crates/a"]).expect("the sources");
        let mut found = files(&["crates/a/src/lib.rs"], &[4, 8, 12, 13]);
        counted.filter(&mut found);
        let lines: Vec<_> = found["crates/a/src/lib.rs"].lines.all.iter().collect();
        assert_eq!(lines, [&13]);
        assert!(counted.has_tests("crates/a/"));

        let mut inventory = Files::new();
        counted.add_uninstrumented(&mut inventory, |_| true);
        assert_eq!(
            inventory.keys().collect::<Vec<_>>(),
            ["crates/a/src/lib.rs", "crates/a/src/nested/inner.rs"]
        );
        // The statement that only a test build compiles isn't in `product`.
        let product = &inventory["crates/a/src/lib.rs"].lines.all;
        assert!(
            product.contains(&10) && product.contains(&13),
            "{product:?}"
        );
        assert!(
            !product.contains(&11) && !product.contains(&12),
            "{product:?}"
        );
        let inner = &inventory["crates/a/src/nested/inner.rs"];
        assert_eq!(inner.figures().lines.show(), "0.0% (0/3)");
        assert_eq!(inner.figures().functions.total, 1);
    }
}
