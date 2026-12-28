// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;

use anyhow::Result;

use super::{Block, Step, output_matches, run_page, verified_blocks};

fn lines(text: &[&str]) -> Vec<String> {
    text.iter().map(|line| (*line).to_owned()).collect()
}

fn block(exit: i32, command: &str, output: &[&str]) -> Block {
    Block {
        line: 1,
        exit,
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
        "```console verified exit=one\n$ true\n```\n",
        "```console verified quiet\n$ true\n```\n",
        "```console verified\noutput\n```\n",
        "```console verified\n```\n",
    ] {
        assert!(verified_blocks(page).is_err(), "{page}");
    }
}

#[test]
fn matches_marked_output_in_full_with_elisions() -> Result<()> {
    let marked = lines(&["vlie ...", "...", "done (1)"]);
    assert!(output_matches(&marked, "vlie 1.2.3\ndone (1)\n")?);
    assert!(output_matches(&marked, "vlie 1.2.3\na\nb\ndone (1)\n")?);
    assert!(!output_matches(&marked, "vlie 1.2.3\ndone (1)\nmore\n")?);
    assert!(!output_matches(&marked, "other\nvlie 1.2.3\ndone (1)\n")?);
    assert!(!output_matches(&marked, "vlie 1.2.3\ndone 1\n")?);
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
