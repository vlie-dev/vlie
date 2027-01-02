// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::path::Path;
    use vlie_xtask::ci::coverage::model::Files;
    use vlie_xtask::ci::coverage::source::*;

    use vlie_test_mocks::xtask_effects::MemoryFileSystem;

    fn write(source: &mut MemoryFileSystem, root: &Path, path: &str, text: &str) {
        source.put_file(root.join(path), text);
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
        let mut source = MemoryFileSystem::default();
        let root = Path::new("repo");
        write(
            &mut source,
            root,
            EXCLUSIONS,
            "[[exclude]]\npath = '/generated\\.rs$'\nreason = \"generated\"\n",
        );
        write(
            &mut source,
            root,
            "crates/a/src/lib.rs",
            "mod generated;\nmod model;\nfn product() {}\n\
             #[cfg(test)]\nmod tests {\n    fn helper() {}\n}\n\
             #[cfg(all(test, unix))]\n#[path = \"elsewhere.rs\"]\nmod more;\n\
             #[cfg(any(test, windows))]\nfn both() {}\n",
        );
        write(
            &mut source,
            root,
            "crates/a/src/generated.rs",
            "fn table() {}\n",
        );
        write(
            &mut source,
            root,
            "crates/a/src/model.rs",
            "#[cfg(test)]\nmod tests;\n#[test]\nfn check() {}\n",
        );
        write(
            &mut source,
            root,
            "crates/a/src/model/tests.rs",
            "fn helper() {}\n",
        );
        write(
            &mut source,
            root,
            "crates/a/src/elsewhere.rs",
            "fn helper() {}\n",
        );
        let counted = Counted::read_with(&source, root, &["crates/a"]).expect("the sources");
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
        let mut source = MemoryFileSystem::default();
        let root = Path::new("repo");
        write(
            &mut source,
            root,
            EXCLUSIONS,
            "[[exclude]]\npath = 'a'\nreason = ' '\n",
        );
        assert!(Counted::read_with(&source, root, &[]).is_err());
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
        let fixture = "tests/crates/vlie-test-mocks/src/test_db.rs";
        assert!(root.join(fixture).is_file());
        assert!(counted.excluded(fixture));
        assert!(!counted.excluded("crates/tools/vlie-xtask-core/src/report.rs"));
    }

    /// The module files are found from the checkout, not from the working
    /// directory, and every form of item can be for tests alone.
    #[test]
    fn modules_and_test_items_of_every_form_are_found() {
        let mut source = MemoryFileSystem::default();
        let root = Path::new("repo");
        write(&mut source, root, EXCLUSIONS, "exclude = []\n");
        write(
            &mut source,
            root,
            "crates/a/src/lib.rs",
            "mod flat;\nmod nested;\n\
             #[cfg(test)]\nstruct Probe;\n\
             struct S;\nimpl S {\n    #[cfg(test)]\n    const N: u8 = 0;\n}\n\
             fn product() {\n    #[cfg(test)]\n    probe();\n    work();\n}\n\
             trait T {\n    fn provided(&self) {}\n}\n",
        );
        write(
            &mut source,
            root,
            "crates/a/src/flat.rs",
            "#[test]\nfn t() {}\n",
        );
        write(
            &mut source,
            root,
            "crates/a/src/nested/mod.rs",
            "mod inner;\n",
        );
        write(
            &mut source,
            root,
            "crates/a/src/nested/inner.rs",
            "pub fn f() {\n    g();\n}\n",
        );
        let counted = Counted::read_with(&source, root, &["crates/a"]).expect("the sources");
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

    #[test]
    fn shared_source_and_directory_binary_targets_are_counted_as_product() {
        let mut source = MemoryFileSystem::default();
        let root = Path::new("repo");
        write(&mut source, root, EXCLUSIONS, "exclude = []");
        write(
            &mut source,
            root,
            "crates/a/src/lib.rs",
            "#[path = \"shared.rs\"]\nmod product;\n#[cfg(test)]\n#[path = \"shared.rs\"]\nmod test_only;",
        );
        write(
            &mut source,
            root,
            "crates/a/src/shared.rs",
            "fn shared() {}",
        );
        write(
            &mut source,
            root,
            "crates/a/src/bin/program/main.rs",
            "fn main() {}",
        );
        let counted = Counted::read_with(&source, root, &["crates/a"]).unwrap();
        assert!(!counted.excluded("crates/a/src/shared.rs"));
        let mut inventory = Files::new();
        counted.add_uninstrumented(&mut inventory, |_| true);
        assert_eq!(
            inventory.keys().collect::<Vec<_>>(),
            ["crates/a/src/bin/program/main.rs", "crates/a/src/shared.rs"]
        );
        assert_eq!(
            inventory["crates/a/src/shared.rs"]
                .figures()
                .functions
                .total,
            1
        );
    }

    #[test]
    fn module_inventory_refuses_cycles_and_paths_outside_the_checkout() {
        let root = Path::new("repo");
        let mut source = MemoryFileSystem::default();
        write(&mut source, root, EXCLUSIONS, "exclude = []");
        write(
            &mut source,
            root,
            "crates/a/src/lib.rs",
            "#[path = \"lib.rs\"]\nmod cycle;",
        );
        assert!(
            Counted::read_with(&source, root, &["crates/a"])
                .err()
                .unwrap()
                .to_string()
                .contains("cyclic module declaration")
        );
        source.put_file("outside.rs", "fn external() {}");
        write(
            &mut source,
            root,
            "crates/a/src/lib.rs",
            "#[path = \"../../../../outside.rs\"]\nmod outside;",
        );
        assert!(
            Counted::read_with(&source, root, &["crates/a"])
                .err()
                .unwrap()
                .to_string()
                .contains("outside the workspace")
        );
    }

    #[test]
    fn module_inventory_handles_a_long_chain_without_recursive_file_traversal() {
        let root = Path::new("repo");
        let mut source = MemoryFileSystem::default();
        write(&mut source, root, EXCLUSIONS, "exclude = []");
        write(
            &mut source,
            root,
            "crates/a/src/lib.rs",
            "#[path = \"m0.rs\"]\nmod child;",
        );
        for index in 0..256 {
            write(
                &mut source,
                root,
                &format!("crates/a/src/m{index}.rs"),
                &format!("#[path = \"m{}.rs\"]\nmod child;", index + 1),
            );
        }
        write(&mut source, root, "crates/a/src/m256.rs", "pub fn end() {}");
        let counted = Counted::read_with(&source, root, &["crates/a"]).unwrap();
        let mut coverage = Files::new();
        counted.add_uninstrumented(&mut coverage, |_| true);
        assert_eq!(
            coverage.keys().collect::<Vec<_>>(),
            ["crates/a/src/m256.rs"]
        );
    }
}
