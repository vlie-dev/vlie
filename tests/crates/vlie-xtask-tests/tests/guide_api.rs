// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public guide verification and support-page consistency contracts.

use vlie_test_support as _;

mod verified {
    use std::ffi::OsString;

    use anyhow::Result;

    use std::fs;
    use std::path::{Path, PathBuf};
    use vlie_xtask_guide::guide::{
        Block, Step, checked_binary, run_guide, run_page, runnable, verified_blocks,
    };

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| (*line).to_owned()).collect()
    }

    fn block(exit: i32, command: &str, output: &[&str]) -> Block {
        Block {
            line: 1,
            exit,
            needs: Vec::new(),
            commands: vec![Step {
                command: command.to_owned(),
                output: lines(output),
            }],
        }
    }

    #[test]
    fn reads_the_commands_and_marked_output_of_verified_blocks_only() -> Result<()> {
        let page = "# Page\n\n```sh\nrm -rf /\n```\n\n\
                    ```console verified exit=1\n$ echo a \\\n  b\n$ vlie check\nfinding\n```\n";
        assert_eq!(
            verified_blocks(page)?,
            [Block {
                line: 7,
                exit: 1,
                needs: Vec::new(),
                commands: vec![
                    Step {
                        command: "echo a \\\n  b".to_owned(),
                        output: Vec::new(),
                    },
                    Step {
                        command: "vlie check".to_owned(),
                        output: lines(&["finding"]),
                    },
                ],
            }]
        );
        Ok(())
    }

    #[test]
    fn rejects_a_block_that_would_silently_not_run_as_written() {
        for page in [
            "```sh verified\n$ true\n```\n",
            "```console verifed exit=1\n$ true\n```\n",
            "```console verifed\n$ true\n```\n",
            "```sh verifed\n$ true\n```\n",
            "```console verified exit=one\n$ true\n```\n",
            "```console verified quiet\n$ true\n```\n",
            "```console needs=nvim\n$ true\n```\n",
            "```console verified needs=\n$ true\n```\n",
            "```console verified\noutput\n```\n",
            "```console verified\n```\n",
        ] {
            assert!(verified_blocks(page).is_err(), "{page}");
        }
    }

    #[test]
    fn matches_marked_output_in_full_with_elisions() -> Result<()> {
        let step = Step {
            command: "vlie".to_owned(),
            output: lines(&["vlie ...", "...", "done (1)"]),
        };
        assert!(step.matches_output("vlie 1.2.3\ndone (1)\n")?);
        assert!(step.matches_output("vlie 1.2.3\na\nb\ndone (1)\n")?);
        assert!(!step.matches_output("vlie 1.2.3\ndone (1)\nmore\n")?);
        assert!(!step.matches_output("other\nvlie 1.2.3\ndone (1)\n")?);
        assert!(!step.matches_output("vlie 1.2.3\ndone 1\n")?);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn fails_on_a_changed_exit_status_or_marked_output() -> Result<()> {
        let project = tempfile::tempdir()?;
        let environment: [(&str, OsString); 0] = [];
        let run = |block: Block| run_page(&[block], project.path(), &environment);

        run(block(3, "echo out; echo err >&2; exit 3", &["out", "err"]))?;
        let status = run(block(0, "exit 3", &[])).map_err(|error| error.to_string());
        assert!(status.is_err_and(|error| error.contains("expected 0")));
        let output = run(block(0, "echo new", &["old"])).map_err(|error| error.to_string());
        assert!(output.is_err_and(|error| error.contains("the output changed")));
        Ok(())
    }

    #[test]
    fn a_guide_with_no_verified_block_fails() -> Result<()> {
        let root = tempfile::tempdir()?;
        let pages = root.path().join("guide/src");
        fs::create_dir_all(&pages)?;
        fs::write(pages.join("page.md"), "```sh\ntrue\n```\n")?;
        let error =
            run_guide(root.path(), Path::new("vlie"), &[], false).map_err(|e| e.to_string());
        assert_eq!(error, Err("no guide page has a verified block".to_owned()));
        Ok(())
    }

    #[cfg(unix)]
    fn script(path: &Path, body: &str) -> Result<()> {
        Ok(vlie_test_support::write_executable(
            path,
            format!("#!/bin/sh\n{body}\n"),
        )?)
    }

    #[cfg(unix)]
    #[test]
    fn builds_each_project_then_runs_every_page_in_order_in_a_fresh_copy_and_home() -> Result<()> {
        let root = tempfile::tempdir()?;
        let pages = root.path().join("guide/src");
        fs::create_dir_all(pages.join("nested"))?;
        for project in ["maven", "gradle"] {
            let dir = root.path().join("guide/projects").join(project);
            fs::create_dir_all(&dir)?;
            fs::write(dir.join("kind"), project)?;
        }
        let bin = root.path().join("bin");
        fs::create_dir(&bin)?;
        script(&bin.join("vlie"), "echo under test")?;
        script(&bin.join("vlied"), "true")?;
        let log = root.path().join("log");
        let record =
            |step: &str| format!("echo \"{step} $(cat kind) $HOME\" >> '{}'", log.display());
        // Each run's first block finds no file a former run left, and its second
        // finds the first block's.
        let page = format!(
            "```console verified\n$ test ! -e used && touch used\n$ {}\n```\n\
             ```console verified\n$ test -e used && {}\n$ vlie\nunder test\n```\n\
             ```console verified\n$ test \"$VLIE_SOURCE\" = '{}'\n```\n",
            record("first"),
            record("second"),
            root.path().display(),
        );
        fs::write(pages.join("b.md"), page)?;
        let nested = format!("```console verified\n$ {}\n```\n", record("nested"));
        fs::write(pages.join("nested/a.md"), nested)?;
        let build = record("build");
        let projects = [("maven", build.as_str()), ("gradle", build.as_str())];

        run_guide(
            root.path(),
            &checked_binary(&bin.join("vlie"))?,
            &projects,
            false,
        )?;

        let log = fs::read_to_string(&log)?;
        let (steps, homes): (Vec<&str>, Vec<&str>) =
            log.lines().filter_map(|line| line.rsplit_once(' ')).unzip();
        assert_eq!(
            steps,
            [
                "build maven",
                "build gradle",
                "first maven",
                "second maven",
                "first gradle",
                "second gradle",
                "nested maven",
                "nested gradle",
            ]
        );
        // One home for each build and each run of a page, shared by its blocks.
        let distinct: std::collections::BTreeSet<&str> = homes.iter().copied().collect();
        assert_eq!(distinct.len(), 6);
        assert_eq!(homes.get(2), homes.get(3));

        let failed = run_guide(
            root.path(),
            &bin.join("vlie"),
            &[("maven", "exit 9")],
            false,
        )
        .map_err(|error| error.to_string());
        assert!(failed.is_err_and(|error| error.contains("the maven project does not build")));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_block_whose_program_is_absent_is_skipped_unless_required() -> Result<()> {
        let bin = tempfile::tempdir()?;
        script(&bin.path().join("present"), "true")?;
        let page = "```console verified needs=present\n$ present\n```\n\
                    ```console verified needs=absent\n$ absent\n```\n";
        let pages = || -> Result<_> { Ok(vec![(PathBuf::from("a.md"), verified_blocks(page)?)]) };
        let path = bin.path().as_os_str();

        let kept = runnable(Path::new(""), pages()?, false, path)?;
        let needs: Vec<_> = kept
            .iter()
            .flat_map(|(_, blocks)| blocks)
            .map(|b| &b.needs)
            .collect();
        assert_eq!(needs, [&["present"]]);
        let error = runnable(Path::new(""), pages()?, true, path).map_err(|e| e.to_string());
        assert_eq!(error, Err("a.md: line 4: `absent` is required".to_owned()));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_page_that_overwrites_the_users_configuration_fails() -> Result<()> {
        let root = tempfile::tempdir()?;
        let pages = root.path().join("guide/src");
        fs::create_dir_all(&pages)?;
        fs::create_dir_all(root.path().join("guide/projects/maven"))?;
        let bin = root.path().join("bin");
        fs::create_dir(&bin)?;
        script(&bin.join("vlie"), "true")?;
        let run = |command: &str| -> Result<()> {
            let page = format!("```console verified\n$ {command}\n```\n");
            fs::write(pages.join("page.md"), page)?;
            run_guide(root.path(), &bin.join("vlie"), &[("maven", "true")], false)
        };

        for file in [
            ".vimrc",
            ".config/emacs/init.el",
            ".config/nvim/init.lua",
            ".config/helix/languages.toml",
        ] {
            run(&format!("echo added >> ~/{file}"))?;
            let error = run(&format!("echo added > ~/{file}")).map_err(|e| e.to_string());
            assert!(
                error.is_err_and(|error| error.contains("overwrites")),
                "{file}"
            );
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn the_binary_under_test_is_a_runnable_vlie_beside_vlied() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let vlie = dir.path().join("vlie");
        let rejected = |path: &Path| checked_binary(path).is_err();

        script(&dir.path().join("other"), "true")?;
        script(&dir.path().join("vlied"), "true")?;
        assert!(rejected(&dir.path().join("other")));
        assert!(rejected(dir.path()));
        assert!(rejected(&vlie));
        fs::write(&vlie, "not a program")?;
        assert!(rejected(&vlie));
        script(&vlie, "true")?;
        assert_eq!(checked_binary(&vlie)?, vlie);
        fs::remove_file(dir.path().join("vlied"))?;
        assert!(rejected(&vlie));
        Ok(())
    }
}

mod support {
    use std::fs;
    use std::path::Path;

    use anyhow::Result;

    use anyhow::{Context, ensure};
    use vlie_xtask_core::workspace::workspace_root;
    use vlie_xtask_guide::guide::support::{check, editor_pages};

    const WORKFLOW: &str = ".github/workflows/release-build.yml";
    const OLDEST: &str = "tests/toolchains/sync/mise.toml";
    const VERSIONS: &str = "crates/base/vlie-core/src/version.rs";
    const CLIENTS: &[&str] = &[
        "emacs", "helix", "neovim", "sublime", "vim", "vscode", "zed",
    ];
    const SOURCES: &[&str] = &[
        "guide/src/supported-platforms.md",
        "SECURITY.md",
        "guide/src/SUMMARY.md",
        "mise.toml",
        WORKFLOW,
        OLDEST,
        VERSIONS,
        "editors/vscode/package.json",
        "editors/neovim/plugin/vlie.lua",
        "editors/vim/coc-vlie/package.json",
    ];

    #[test]
    fn the_support_page_matches_its_sources() -> Result<()> {
        check(&workspace_root()?)
    }

    /// A directory holding a copy of every source, on which the check passes.
    fn copy_sources() -> Result<tempfile::TempDir> {
        let root = workspace_root()?;
        let copy = tempfile::tempdir()?;
        let pages = CLIENTS.iter().flat_map(|client| {
            [
                format!("editors/{client}/README.md"),
                format!("guide/src/editors/{client}.md"),
            ]
        });
        for file in SOURCES.iter().map(|file| (*file).to_owned()).chain(pages) {
            let target = copy.path().join(&file);
            fs::create_dir_all(target.parent().context("a source has a directory")?)?;
            fs::copy(root.join(&file), target)?;
        }
        check(copy.path())?;
        Ok(copy)
    }

    fn replace(root: &Path, file: &str, from: &str, to: &str) -> Result<()> {
        let text =
            fs::read_to_string(root.join(file)).with_context(|| format!("reading {file}"))?;
        ensure!(text.contains(from), "{file} lacks `{from}`");
        fs::write(root.join(file), text.replacen(from, to, 1))?;
        Ok(())
    }

    #[test]
    fn a_changed_source_fails_the_check() -> Result<()> {
        let flow_entry = "include:\n          - { platform: linux-x64-glibc, \
                          target: x86_64-unknown-linux-gnu, runner: ubuntu-22.04 }\n";
        for (file, from, to) in [
            (WORKFLOW, "platform: win32-arm64", "platform: win32-x86"),
            (
                WORKFLOW,
                "target: aarch64-apple-darwin",
                "target: x86_64-apple-darwin",
            ),
            (WORKFLOW, "include:\n", flow_entry),
            (WORKFLOW, "runner: ubuntu-22.04\n", "runner: ubuntu-24.04\n"),
            (WORKFLOW, r#"TARGET: "11.0""#, r#"TARGET: "12.0""#),
            (VERSIONS, "JavaVersion(8)", "JavaVersion(7)"),
            (
                VERSIONS,
                "LATEST: JavaVersion = JavaVersion(27)",
                "LATEST: JavaVersion = JavaVersion(28)",
            ),
            (
                VERSIONS,
                "MIN: KotlinVersion = KotlinVersion::new(2, 0)",
                "MIN: KotlinVersion = KotlinVersion::new(2, 1)",
            ),
            (
                VERSIONS,
                "V2_5: KotlinVersion = KotlinVersion::new(2, 5)",
                "V2_5: KotlinVersion = KotlinVersion::new(2, 6)",
            ),
            ("mise.toml", "temurin-27.", "temurin-28."),
            ("mise.toml", "gradle = \"", "gradle = \"1"),
            ("mise.toml", "maven = \"", "maven = \"1"),
            (OLDEST, "gradle = \"5.5.1", "gradle = \"5.6"),
            (OLDEST, "temurin-11.", "temurin-17."),
            (
                "editors/vscode/package.json",
                r#""vscode": "^"#,
                r#""vscode": "^9"#,
            ),
            ("editors/neovim/plugin/vlie.lua", "nvim-0.11", "nvim-0.12"),
            (
                "editors/vim/coc-vlie/package.json",
                r#""coc": "^"#,
                r#""coc": "^9"#,
            ),
            (
                "SECURITY.md",
                "including pre-releases",
                "except pre-releases",
            ),
        ] {
            let copy = copy_sources()?;
            replace(copy.path(), file, from, to)?;
            assert!(check(copy.path()).is_err(), "{file}: `{to}` passed");
        }
        Ok(())
    }

    #[test]
    fn a_client_without_its_guide_page_fails_the_check() -> Result<()> {
        let added = copy_sources()?;
        fs::create_dir(added.path().join("editors/kate"))?;
        let error = editor_pages(added.path()).map_err(|error| error.to_string());
        assert!(error.is_err_and(|error| error.contains("guide/src/editors/kate.md")));

        let summary = "guide/src/SUMMARY.md";
        let readme = "editors/vim/README.md";
        let entry = "  - [Zed](editors/zed.md)";
        let link = "[setup page](https://vlie.dev/editors/vim)";
        for (file, from, to) in [
            (summary, "(editors/zed.md)", "(zed.md)"),
            (summary, entry, "<!-- - [Zed](editors/zed.md) -->"),
            (summary, entry, "\n```\n- [Zed](editors/zed.md)\n```\n"),
            (readme, "vlie.dev/editors/vim", "vlie.dev/vim"),
            (readme, "vlie.dev/editors/vim", "vlie.dev/editors/vimium"),
            (
                readme,
                "vlie.dev/editors/vim",
                "vlie.dev/editors/vim/unrelated",
            ),
            (
                readme,
                link,
                "<!-- [setup page](https://vlie.dev/editors/vim) -->",
            ),
            (readme, link, "`[setup page](https://vlie.dev/editors/vim)`"),
        ] {
            let copy = copy_sources()?;
            replace(copy.path(), file, from, to)?;
            assert!(editor_pages(copy.path()).is_err(), "{file}: `{to}` passed");
        }

        let removed = copy_sources()?;
        fs::remove_file(removed.path().join("guide/src/editors/helix.md"))?;
        assert!(
            editor_pages(removed.path()).is_err(),
            "a removed page passed"
        );
        Ok(())
    }

    #[test]
    fn an_added_or_removed_editor_client_fails_the_check() -> Result<()> {
        let added = copy_sources()?;
        fs::create_dir(added.path().join("editors/kate"))?;
        fs::write(added.path().join("editors/kate/README.md"), "# Kate\n")?;
        assert!(check(added.path()).is_err(), "an added client passed");

        for client in CLIENTS {
            let removed = copy_sources()?;
            fs::remove_file(removed.path().join(format!("editors/{client}/README.md")))?;
            assert!(check(removed.path()).is_err(), "removing {client} passed");
        }
        Ok(())
    }

    #[test]
    fn an_unlisted_guide_page_fails_the_check() -> Result<()> {
        let copy = copy_sources()?;
        fs::write(copy.path().join("guide/src/orphan.md"), "# Orphan\n")?;
        let error = check(copy.path()).map_err(|error| error.to_string());
        assert!(error.is_err_and(|error| error.contains("orphan.md")));
        Ok(())
    }
}
