// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use vlie::cli::Cli;
use vlied_logging::request_of;

/// A record names the workspace the command was pointed at.
#[test]
fn a_request_names_the_workspace_of_its_command() {
    use clap::Parser as _;

    for (args, request, workspace) in [
        (&["check", "--project", "a"][..], "check", "a"),
        (&["sync", "--project-dir", "a"], "sync", "a"),
        (&["run", "--root", "a", "x"], "run", "a"),
        (&["eval", "--root", "a", "1"], "eval", "a"),
        (&["def", "--root", "a", "A"], "def", "a"),
        (&["type-def", "--root", "a", "A"], "type-def", "a"),
        (&["impls", "--root", "a", "A"], "impls", "a"),
        (&["refs", "--root", "a", "A"], "refs", "a"),
        (
            &["hierarchy", "--root", "a", "A", "--type"],
            "hierarchy",
            "a",
        ),
        (&["symbols", "--root", "a", "A"], "symbols", "a"),
        (&["outline", "--root", "a", "A.java"], "outline", "a"),
        (&["hover", "--root", "a", "A"], "hover", "a"),
        (&["type-at", "--root", "a", "A"], "type-at", "a"),
        (&["trust", "--grant", "a"], "trust", "a"),
        (&["trust", "--revoke", "a"], "trust", "a"),
        (&["fmt", "a"], "fmt", "a"),
        (&["lsp"], "lsp", "."),
        (&["mcp", "--root", "a"], "mcp", "a"),
    ] {
        let cli = Cli::try_parse_from(["vlie"].iter().chain(args)).expect("parses");
        assert_eq!(
            request_of(&cli),
            (request, PathBuf::from(workspace)),
            "{args:?}"
        );
    }
}
