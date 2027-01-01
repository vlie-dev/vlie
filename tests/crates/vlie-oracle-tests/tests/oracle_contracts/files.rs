// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use std::{
        fs,
        path::{Path, PathBuf},
    };
    use vlie_oracle::oracle::files::*;
    use vlie_sync_dispatch::sync::PROJECT_CONFIG_VERSION;

    fn staged_roots(paths: &[PathBuf], work: &Path) -> Vec<(String, PathBuf)> {
        let staged = stage_inputs(paths, work, false).unwrap();
        staged.into_iter().map(|s| (s.name, s.root)).collect()
    }

    /// REQ-9746: files of one language version in two inputs are two
    /// modules, as files without a version are.
    #[test]
    fn a_language_version_keeps_the_module_of_each_input() {
        let dir = tempfile::tempdir().unwrap();
        let inputs = ["a", "b"].map(|input| {
            let input = dir.path().join(input);
            fs::create_dir(&input).unwrap();
            fs::write(input.join("K.kt"), "//! language-version: 2.1\nclass K\n").unwrap();
            input
        });

        let roots = staged_roots(&inputs, &dir.path().join("work"));

        assert_eq!(roots.len(), 2);
        assert_ne!(roots[0].1, roots[1].1);
    }

    /// javac reads a source by its own `-encoding`, so bytes that are no
    /// UTF-8 are its to judge, and a directory named like a source is none.
    #[test]
    fn a_source_is_staged_as_its_bytes_and_a_directory_is_no_source() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("in");
        fs::create_dir_all(input.join("Pack.java")).unwrap();
        fs::write(input.join("A.java"), b"class A { char c = '\xe9'; }\n").unwrap();
        let work = dir.path().join("work");

        let staged = stage_inputs(&[input], &work, false).unwrap();

        assert_eq!(staged.len(), 1);
        let copy = fs::read(&staged[0].path).unwrap();
        assert_eq!(copy, b"class A { char c = '\xe9'; }\n");
    }

    /// The generated model states the current version and its module edge
    /// completeness, so no fallback for an older model has to fill them in.
    #[test]
    fn the_generated_model_states_the_current_version_and_edge_completeness() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("src");
        let project = Project {
            dir: dir.path(),
            modules: vec![Module {
                root: &root,
                language_version: None,
                stdlib: None,
                files: Vec::new(),
            }],
        };

        write_project(&project, "").unwrap();

        // The file as written: the loader brings an older version up to date.
        let text = fs::read_to_string(dir.path().join(".vlie/project.json")).unwrap();
        let config: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            (&config["version"], &config["module_edges_complete"]),
            (
                &serde_json::json!(PROJECT_CONFIG_VERSION),
                &serde_json::json!(true)
            )
        );
    }
}
