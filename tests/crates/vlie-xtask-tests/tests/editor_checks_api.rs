// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Editor verification contracts exercised without installed editor clients.

use vlie_test_support as _;

mod cases {
    use anyhow::bail;
    use std::process::{Command, ExitCode};
    use std::time::{Duration, Instant};
    use vlie_xtask_editor_checks::editor_test::{
        Cases, ClientTestArgs, Outcome, missing, run_within, run_within_clock,
    };

    #[test]
    fn a_missing_tool_skips_unless_it_is_required() {
        assert!(matches!(
            missing(false, "Emacs").unwrap(),
            Outcome::Skipped(reason) if reason == "Emacs is required"
        ));
        assert_eq!(
            missing(true, "Emacs").unwrap_err().to_string(),
            "Emacs is required"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_process_that_outlives_its_limit_is_killed_and_reaped() {
        let directory = tempfile::tempdir().unwrap();
        let pid = directory.path().join("pid");
        let mut sleeper = Command::new("sh");
        sleeper
            .args([
                "-c",
                "echo $$ > \"$1.part\"; mv \"$1.part\" \"$1\"; exec sleep 30",
                "sh",
            ])
            .arg(&pid);
        let started = Instant::now();
        let limit = Duration::from_millis(100);
        let mut first = true;
        let error = run_within_clock(&mut sleeper, limit, true, || {
            if std::mem::take(&mut first) || !pid.exists() {
                started
            } else {
                started + limit
            }
        })
        .err()
        .expect("a process past its limit fails");
        assert!(error.to_string().contains("didn't finish in 0 seconds"));
        let pid = std::fs::read_to_string(pid).unwrap();
        let alive = Command::new("kill")
            .args(["-0", pid.trim()])
            .output()
            .unwrap();
        assert!(!alive.status.success(), "process {pid} still runs");
    }

    fn selection(tests: &[&str]) -> ClientTestArgs {
        ClientTestArgs {
            quiet: true,
            verbose: false,
            failfast: false,
            tests: tests.iter().map(|test| (*test).to_owned()).collect(),
        }
    }

    #[test]
    fn selectors_name_a_case_its_class_or_its_test() {
        for selector in ["Specs.test_client", "Specs", "test_client"] {
            assert!(Cases::selects(selector, "Specs.test_client"), "{selector}");
        }
        assert!(!Cases::selects("test_trust", "Specs.test_client"));
    }

    #[test]
    fn only_the_selected_cases_run_and_an_unknown_selector_fails() {
        let mut ran = Vec::new();
        let mut cases = Cases::new(&selection(&["test_b"]));
        for name in ["A.test_a", "A.test_b"] {
            cases.case(name, || {
                ran.push(name);
                Ok(Outcome::Passed)
            });
        }
        assert_eq!(ran, ["A.test_b"]);
        assert_eq!(cases.finish(), ExitCode::SUCCESS);
        let mut unknown = Cases::new(&selection(&["test_c"]));
        unknown.case("A.test_a", || Ok(Outcome::Passed));
        assert_eq!(unknown.finish(), ExitCode::FAILURE);
    }

    #[test]
    fn failfast_stops_after_the_first_failure() {
        let mut args = selection(&[]);
        args.failfast = true;
        let mut cases = Cases::new(&args);
        let mut ran = 0;
        for _ in 0..3 {
            cases.case("A.test_a", || {
                ran += 1;
                bail!("broken")
            });
        }
        assert_eq!(ran, 1);
        assert_eq!(cases.finish(), ExitCode::FAILURE);
    }

    #[test]
    fn a_selected_case_behind_a_failure_is_not_reported_as_unknown() {
        let mut args = selection(&["test_a", "test_b", "test_c"]);
        args.failfast = true;
        let mut cases = Cases::new(&args);
        cases.case("A.test_a", || bail!("broken"));
        cases.case("A.test_b", || Ok(Outcome::Passed));
        assert_eq!(cases.unknown(), ["test_c"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_killed_process_shows_what_it_had_written() {
        let mut stuck = Command::new("sh");
        stuck.args(["-c", "echo reached the sync; exec sleep 30"]);
        let error = run_within(&mut stuck, Duration::from_secs(1), true)
            .err()
            .expect("a process past its limit fails");
        assert!(error.to_string().contains("reached the sync"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn captured_output_comes_back() {
        let mut echo = Command::new("sh");
        echo.args(["-c", "echo out; echo err >&2; exit 3"]);
        let finished = run_within(&mut echo, Duration::from_secs(30), true).unwrap();
        assert_eq!(finished.status.code(), Some(3));
        assert_eq!(
            (finished.stdout.trim(), finished.stderr.trim()),
            ("out", "err")
        );
    }
}

mod helix {
    use std::path::Path;
    use vlie_xtask_editor_checks::editor_test::helix::check_configuration;

    fn repository_root() -> std::path::PathBuf {
        vlie_xtask_core::workspace::find_workspace_root(Path::new(env!("CARGO_MANIFEST_DIR")))
            .expect("the crate is inside the workspace")
    }

    fn with_languages(text: &str) -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        let helix = directory.path().join("editors/helix");
        std::fs::create_dir_all(&helix).unwrap();
        std::fs::write(helix.join("languages.toml"), text).unwrap();
        directory
    }

    #[test]
    fn the_repository_configuration_passes() {
        check_configuration(&repository_root()).unwrap();
    }

    #[test]
    fn a_changed_server_command_fails() {
        let text = std::fs::read_to_string(repository_root().join("editors/helix/languages.toml"))
            .unwrap()
            .replace("args = [\"lsp\"]", "args = [\"serve\"]");
        let directory = with_languages(&text);
        assert!(check_configuration(directory.path()).is_err());
    }

    #[test]
    fn a_language_with_another_server_fails() {
        let text = std::fs::read_to_string(repository_root().join("editors/helix/languages.toml"))
            .unwrap()
            .replacen(
                "language-servers = [\"vlie\"]",
                "language-servers = [\"other\"]",
                1,
            );
        let directory = with_languages(&text);
        assert!(check_configuration(directory.path()).is_err());
    }

    #[test]
    fn a_missing_java_formatter_fails() {
        let text = std::fs::read_to_string(repository_root().join("editors/helix/languages.toml"))
            .unwrap()
            .lines()
            .filter(|line| !line.starts_with("formatter"))
            .collect::<Vec<_>>()
            .join("\n");
        let directory = with_languages(&text);
        let error = check_configuration(directory.path()).unwrap_err();
        assert!(error.to_string().contains("no formatter"));
    }
}

mod emacs {
    use std::path::{Path, PathBuf};
    use vlie_xtask_editor_checks::editor_test::emacs::check_configuration;

    fn repository_root() -> PathBuf {
        vlie_xtask_core::workspace::find_workspace_root(Path::new(env!("CARGO_MANIFEST_DIR")))
            .expect("the crate is inside the workspace")
    }

    #[test]
    fn the_repository_configuration_passes() {
        check_configuration(&repository_root()).unwrap();
    }

    #[test]
    fn a_missing_item_or_unbalanced_parenthesis_fails() {
        let elisp =
            std::fs::read_to_string(repository_root().join("editors/emacs/vlie.el")).unwrap();
        for (broken, expected) in [
            (
                elisp.replace("vlie-eglot-server", "other"),
                "vlie-eglot-server",
            ),
            (format!("{elisp}("), "`(`"),
        ] {
            let directory = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(directory.path().join("editors/emacs")).unwrap();
            std::fs::write(directory.path().join("editors/emacs/vlie.el"), broken).unwrap();
            let error = check_configuration(directory.path()).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
    }
}

mod input_server {
    use serde_json::{Value, json};
    use vlie_xtask_editor_checks::editor_test::input_server::{read_message, serve};

    fn frame(message: &Value) -> Vec<u8> {
        let body = serde_json::to_vec(message).unwrap();
        let mut framed = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
        framed.extend(body);
        framed
    }

    /// The server's replies to `messages`, and what it reported.
    fn converse(messages: &[Value]) -> (Vec<Value>, Option<Value>) {
        let directory = tempfile::tempdir().unwrap();
        let report = directory.path().join("input.json");
        let input: Vec<u8> = messages.iter().flat_map(frame).collect();
        let mut output = Vec::new();
        serve(input.as_slice(), &mut output, &report).unwrap();
        let mut replies = Vec::new();
        let mut rest = output.as_slice();
        while !rest.is_empty() {
            replies.push(read_message(&mut rest).unwrap().unwrap());
        }
        let seen = std::fs::read(&report)
            .ok()
            .map(|bytes| serde_json::from_slice(&bytes).unwrap());
        (replies, seen)
    }

    fn initialize(experimental: &Value) -> Value {
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
               "params": {"capabilities": {"experimental": experimental}}})
    }

    fn initialized() -> Value {
        json!({"jsonrpc": "2.0", "method": "initialized", "params": {}})
    }

    #[test]
    fn asks_both_questions_and_reports_what_the_client_declared_and_answered() {
        let (replies, seen) = converse(&[
            initialize(&json!({"vlieInputRequest": true})),
            initialized(),
            json!({"jsonrpc": "2.0", "id": "input-0", "result": "Old"}),
            json!({"jsonrpc": "2.0", "id": "input-1", "result": null}),
        ]);
        assert_eq!(replies[0]["id"], 1);
        assert_eq!(
            replies[0]["result"]["capabilities"]["experimental"]["vlie"]["protocol"],
            5
        );
        assert_eq!(replies[1]["method"], "vlie/inputRequest");
        assert_eq!(replies[1]["id"], "input-0");
        assert_eq!(replies[1]["params"]["default"], "Old");
        assert_eq!(replies[2]["id"], "input-1");
        assert_eq!(replies[2]["params"]["default"], "Dismissed");
        assert_eq!(replies.len(), 3);
        assert_eq!(
            seen.unwrap(),
            json!({"declared": true, "answers": ["Old", null]})
        );
    }

    #[test]
    fn a_client_that_declares_nothing_is_reported_as_such() {
        let (_, seen) = converse(&[
            initialize(&Value::Null),
            initialized(),
            json!({"jsonrpc": "2.0", "id": "input-0", "result": "x"}),
        ]);
        assert_eq!(seen.unwrap()["declared"], Value::Null);
    }

    #[test]
    fn an_error_reply_is_kept_whole_unlike_a_dismissal() {
        let error = json!({"jsonrpc": "2.0", "id": "input-0",
                           "error": {"code": -32601, "message": "no"}});
        let (_, seen) = converse(&[initialize(&json!({})), initialized(), error.clone()]);
        assert_eq!(seen.unwrap()["answers"], json!([error]));
    }

    #[test]
    fn other_requests_are_answered_with_null_and_notifications_ignored() {
        let (replies, seen) = converse(&[
            json!({"jsonrpc": "2.0", "id": 9, "method": "workspace/configuration"}),
            json!({"jsonrpc": "2.0", "method": "textDocument/didOpen"}),
            json!({"jsonrpc": "2.0", "method": "exit"}),
            json!({"jsonrpc": "2.0", "id": 10, "method": "never/read"}),
        ]);
        assert_eq!(
            replies,
            [json!({"jsonrpc": "2.0", "id": 9, "result": null})]
        );
        assert!(seen.is_none());
    }
}

mod neovim {
    use anyhow::Result;
    use regex::Regex;
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};
    #[cfg(unix)]
    use vlie_xtask_editor_checks::editor_test::neovim::run_e2e_project;
    use vlie_xtask_editor_checks::editor_test::{
        Outcome,
        neovim::{
            Tools, check_grammar_pins, check_semantic_legend, check_settings, check_version,
            lua_table, run_spec,
        },
    };

    fn repository_root() -> PathBuf {
        vlie_xtask_core::workspace::find_workspace_root(Path::new(env!("CARGO_MANIFEST_DIR")))
            .expect("the crate is inside the workspace")
    }

    fn unreachable_java() -> Result<Option<OsString>> {
        panic!("Java was asked before the spec's tools were found")
    }

    #[test]
    fn a_spec_without_neovim_skips_before_java_is_asked() {
        let tools = Tools {
            nvim: None,
            server: None,
        };
        let root = repository_root();
        let skipped = run_spec(&root, false, &tools, unreachable_java, "unit", false, &[]).unwrap();
        assert!(matches!(skipped, Outcome::Skipped(reason) if reason == "Neovim is required"));
        let refused = run_spec(&root, true, &tools, unreachable_java, "unit", false, &[]);
        assert_eq!(refused.unwrap_err().to_string(), "Neovim is required");
    }

    #[test]
    fn a_spec_that_needs_a_server_skips_without_one_and_before_java() {
        let tools = Tools {
            nvim: Some(PathBuf::from("nvim")),
            server: None,
        };
        let root = repository_root();
        let skipped =
            run_spec(&root, false, &tools, unreachable_java, "client", true, &[]).unwrap();
        assert!(
            matches!(skipped, Outcome::Skipped(reason) if reason == "a built vlie is required")
        );
        let refused = run_spec(&root, true, &tools, unreachable_java, "client", true, &[]);
        assert_eq!(refused.unwrap_err().to_string(), "a built vlie is required");
    }

    #[test]
    fn a_java_lookup_failure_fails_only_its_spec() {
        let tools = Tools {
            nvim: Some(PathBuf::from("nvim")),
            server: None,
        };
        let failing = || -> Result<Option<OsString>> { Err(anyhow::anyhow!("java didn't answer")) };
        let error = run_spec(
            &repository_root(),
            false,
            &tools,
            failing,
            "unit",
            false,
            &[],
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "java didn't answer");
    }

    #[cfg(unix)]
    #[test]
    fn an_end_to_end_run_passes_only_when_its_script_reached_the_end() {
        let directory = tempfile::tempdir().unwrap();
        let fixture = directory.path().join("maven");
        std::fs::create_dir(&fixture).unwrap();
        // What the script the job runs prints last.
        let script =
            std::fs::read_to_string(repository_root().join("editors/neovim/e2e.lua")).unwrap();
        let last = script
            .lines()
            .rev()
            .find_map(|line| line.trim().strip_prefix("print('")?.strip_suffix("')"))
            .expect("the script prints its result");
        for (body, passes) in [
            (format!("echo '{last}' >&2"), true),
            (format!("echo '{last}'"), true),
            ("echo 'Vlie project sync completed'".to_owned(), false),
            ("exit 0".to_owned(), false),
            (format!("echo '{last}'; exit 1"), false),
        ] {
            let nvim = directory.path().join("nvim");
            vlie_test_support::write_executable(&nvim, format!("#!/bin/sh\n{body}\n")).unwrap();
            let result = run_e2e_project(&nvim, directory.path(), &fixture, directory.path());
            assert_eq!(result.is_ok(), passes, "{body}: {result:?}");
        }
    }

    #[test]
    fn the_plugin_repeats_the_grammar_pins() {
        check_grammar_pins(&repository_root()).unwrap();
    }

    #[test]
    fn the_plugin_returns_the_workspace_version() {
        check_version(&repository_root()).unwrap();
    }

    #[test]
    fn the_legend_has_highlight_links() {
        check_semantic_legend(&repository_root()).unwrap();
    }

    #[test]
    fn the_settings_tables_match_the_schema_and_the_manifest() {
        let root = repository_root();
        let schema =
            std::fs::read_to_string(root.join("editors/vscode/schema/settings.schema.json"))
                .unwrap();
        check_settings(&root, &schema).unwrap();
    }

    /// A copy of what the checks read, with `file` rewritten by `edit`.
    fn edited(file: &str, edit: impl Fn(&str) -> String) -> tempfile::TempDir {
        let root = repository_root();
        let copy = tempfile::tempdir().unwrap();
        for path in [
            "Cargo.toml",
            "grammars/tree-sitter/pins.toml",
            "editors/neovim/lua/vlie/pins.lua",
            "editors/neovim/lua/vlie/version.lua",
            "editors/neovim/lua/vlie/settings.lua",
            "editors/neovim/lua/vlie/highlights.lua",
            "editors/neovim/doc/vlie.txt",
            "editors/vscode/package.json",
            "editors/vscode/schema/settings.schema.json",
            "crates/ide/vlie-ide-semantic-tokens/src/lib.rs",
        ] {
            let target = copy.path().join(path);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            let text = std::fs::read_to_string(root.join(path)).unwrap();
            std::fs::write(target, if path == file { edit(&text) } else { text }).unwrap();
        }
        copy
    }

    #[test]
    fn a_moved_pin_or_version_fails() {
        let pins =
            std::fs::read_to_string(repository_root().join("grammars/tree-sitter/pins.toml"))
                .unwrap();
        let commit = pins
            .lines()
            .find_map(|line| line.strip_prefix("commit = \""))
            .expect("a pinned commit")
            .trim_end_matches('"')
            .to_owned();
        let moved = edited("grammars/tree-sitter/pins.toml", |text| {
            text.replace(&commit, &"0".repeat(40))
        });
        assert!(check_grammar_pins(moved.path()).is_err());
        let version = edited("editors/neovim/lua/vlie/version.lua", |text| {
            Regex::new(r"return '[^']+'")
                .unwrap()
                .replace(text, "return '0.0.0-other'")
                .into_owned()
        });
        assert!(check_version(version.path()).is_err());
    }

    #[test]
    fn a_changed_setting_kind_fails() {
        let changed = edited("editors/neovim/lua/vlie/settings.lua", |text| {
            text.replacen("'boolean'", "'string'", 1)
        });
        let schema = std::fs::read_to_string(
            changed
                .path()
                .join("editors/vscode/schema/settings.schema.json"),
        )
        .unwrap();
        assert!(check_settings(changed.path(), &schema).is_err());
    }

    #[test]
    fn a_legend_entry_without_a_link_fails() {
        let unlinked = edited("editors/neovim/lua/vlie/highlights.lua", |text| {
            Regex::new(r"\['@lsp\.(type|mod)\.[A-Za-z]+'\]")
                .unwrap()
                .replace_all(text, "['@lsp.gone']")
                .into_owned()
        });
        assert!(check_semantic_legend(unlinked.path()).is_err());
    }

    #[test]
    fn lua_tables_read_as_json_schema_kinds() {
        let lua =
            "M.schema = {\n  ['a.b'] = 'boolean',\n  ['c'] = 'table',\n  ['d'] = {'x', 'y'},\n}\n";
        let table = lua_table(lua, "schema").unwrap();
        assert_eq!(table["a.b"], ("boolean".to_owned(), None));
        assert_eq!(table["c"], ("object".to_owned(), None));
        assert_eq!(
            table["d"],
            (
                "string".to_owned(),
                Some(vec!["x".to_owned(), "y".to_owned()])
            )
        );
    }
}
