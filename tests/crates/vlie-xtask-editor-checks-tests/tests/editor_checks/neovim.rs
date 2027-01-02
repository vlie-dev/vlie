// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::host::{TestHost, outcome, selection};
use regex::Regex;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use vlie_xtask_editor_checks::editor_test::{
    Outcome, Prerequisites,
    neovim::{
        SettingsSources, Spec, Tools, build_parsers, check_grammar_pins, check_semantic_legend,
        check_settings, check_version, lua_table, run_e2e, run_e2e_project, run_spec, run_specs,
    },
};

fn spec(name: &str, needs_server: bool) -> Spec<'_> {
    Spec {
        name,
        needs_server,
        extra: &[],
    }
}

#[test]
fn a_spec_without_neovim_skips_before_java_is_asked() {
    let tools = Tools {
        nvim: None,
        server: None,
    };
    let mut host = TestHost::new([]);
    let root = Path::new("checkout");
    let skipped = run_spec(
        &mut host,
        root,
        Prerequisites::Optional,
        &tools,
        spec("unit", false),
    )
    .unwrap();
    assert!(matches!(skipped, Outcome::Skipped(reason) if reason == "Neovim is required"));
    let refused = run_spec(
        &mut host,
        root,
        Prerequisites::Required,
        &tools,
        spec("unit", false),
    );
    assert_eq!(refused.unwrap_err().to_string(), "Neovim is required");
    assert!(host.lookups.borrow().is_empty());
    assert!(host.calls.calls().is_empty());
}

#[test]
fn a_spec_that_needs_a_server_skips_without_one_and_before_java() {
    let tools = Tools {
        nvim: Some(PathBuf::from("nvim")),
        server: None,
    };
    let mut host = TestHost::new([]);
    let root = Path::new("checkout");
    let skipped = run_spec(
        &mut host,
        root,
        Prerequisites::Optional,
        &tools,
        spec("client", true),
    )
    .unwrap();
    assert!(matches!(skipped, Outcome::Skipped(reason) if reason == "a built vlie is required"));
    let refused = run_spec(
        &mut host,
        root,
        Prerequisites::Required,
        &tools,
        spec("client", true),
    );
    assert_eq!(refused.unwrap_err().to_string(), "a built vlie is required");
    assert!(host.lookups.borrow().is_empty());
}

#[test]
fn a_java_lookup_failure_fails_only_its_spec() {
    let tools = Tools {
        nvim: Some(PathBuf::from("nvim")),
        server: None,
    };
    let mut host = TestHost::new([Err(anyhow::anyhow!("java didn't answer"))]);
    host.programs
        .insert("java".to_owned(), PathBuf::from("java"));
    let error = run_spec(
        &mut host,
        Path::new("checkout"),
        Prerequisites::Optional,
        &tools,
        spec("unit", false),
    )
    .unwrap_err();
    assert_eq!(error.to_string(), "java didn't answer");
    assert_eq!(&*host.lookups.borrow(), &["java"]);
    assert_eq!(host.calls.calls().len(), 1);
}

#[test]
fn a_neovim_spec_uses_its_own_environment_and_checks_completion() {
    let tools = Tools {
        nvim: Some(PathBuf::from("tools/nvim")),
        server: Some(PathBuf::from("bin/vlie")),
    };
    for (code, printed, passes) in [
        (0, "SPEC-DONE", true),
        (0, "started", false),
        (1, "SPEC-DONE", false),
    ] {
        let mut host = TestHost::new([
            outcome(0, "", "java.home = /jdk\n"),
            outcome(code, printed, ""),
        ]);
        host.programs
            .insert("java".to_owned(), PathBuf::from("java"));
        host.environment.insert("PATH".to_owned(), "tools".into());
        let parsers = OsString::from("parsers");
        let result = run_spec(
            &mut host,
            Path::new("checkout"),
            Prerequisites::Optional,
            &tools,
            Spec {
                name: "treesitter",
                needs_server: true,
                extra: &[("VLIE_TEST_PARSERS", &parsers)],
            },
        );
        assert_eq!(result.is_ok(), passes);
        let calls = host.calls.calls();
        assert_eq!(calls[0].program, "java");
        assert_eq!(calls[0].args, ["-XshowSettings:properties", "-version"]);
        let command = &calls[1];
        assert_eq!(command.program, "tools/nvim");
        assert_eq!(command.limit, Some(Duration::from_secs(600)));
        assert_eq!(
            command.args.last().unwrap(),
            Path::new("checkout/editors/neovim/test/spec/treesitter.lua").as_os_str()
        );
        assert_eq!(command.environment("JAVA_HOME").unwrap(), "/jdk");
        assert_eq!(
            command.environment("VLIE_TEST_BINARY").unwrap(),
            Path::new("bin/vlie").as_os_str()
        );
        assert_eq!(command.environment("VLIE_TEST_PARSERS").unwrap(), "parsers");
        assert_eq!(command.environment("VLIE_NO_DAEMON").unwrap(), "1");
        assert_eq!(
            command.environment("XDG_CONFIG_HOME").unwrap(),
            Path::new("scratch/vlie-nvim-0/config").as_os_str()
        );
        assert_eq!(
            std::env::split_paths(command.environment("PATH").unwrap()).next(),
            Some(PathBuf::from("bin"))
        );
    }
}

#[test]
fn an_end_to_end_run_passes_only_when_its_script_reached_the_end() {
    let script = include_str!("../../../../../editors/neovim/e2e.lua");
    let last = script
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix("print('")?.strip_suffix("')"))
        .unwrap();
    for (code, stdout, stderr, passes) in [
        (0, "", last, true),
        (0, last, "", true),
        (0, "Vlie project sync completed", "", false),
        (0, "", "", false),
        (1, last, "", false),
    ] {
        let mut host = TestHost::new([outcome(code, stdout, stderr)]);
        host.files.put_file("fixture/maven/pom.xml", "fixture");
        let result = run_e2e_project(
            &mut host,
            Path::new("nvim"),
            Path::new("client"),
            Path::new("fixture/maven"),
            Path::new("bin"),
        );
        assert_eq!(result.is_ok(), passes);
        let command = &host.calls.calls()[0];
        assert_eq!(
            command.cwd.as_deref(),
            Some(Path::new("scratch/vlie-nvim-maven-0/workspace"))
        );
        assert_eq!(
            command.environment("VLIE_E2E_PROJECT").unwrap(),
            Path::new("scratch/vlie-nvim-maven-0/workspace").as_os_str()
        );
        assert_eq!(command.limit, Some(Duration::from_secs(360)));
    }
}

#[test]
fn neovim_e2e_runs_the_two_isolated_projects_in_order() {
    let last = "Vlie dependency navigation and the deliberate diagnostic arrived";
    let mut host = TestHost::new([outcome(0, last, ""), outcome(0, "", last)]);
    host.environment
        .insert("VLIE_E2E_FIXTURES".to_owned(), "fixture".into());
    host.environment
        .insert("VLIE_E2E_BINARY".to_owned(), "tools/vlie".into());
    host.files.put_directory("fixture/maven");
    host.files.put_directory("fixture/gradle");
    run_e2e(&mut host, Path::new("checkout")).unwrap();
    let calls = host.calls.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        calls[0].cwd.as_deref(),
        Some(Path::new("scratch/vlie-nvim-maven-0/workspace"))
    );
    assert_eq!(
        calls[1].cwd.as_deref(),
        Some(Path::new("scratch/vlie-nvim-gradle-1/workspace"))
    );
    assert_eq!(
        std::env::split_paths(calls[0].environment("PATH").unwrap()).next(),
        Some(PathBuf::from("tools"))
    );
}

#[test]
fn neovim_grammar_build_fetches_the_exact_pin_and_compiles_present_units() {
    let mut host = TestHost::new([
        outcome(0, "", ""),
        outcome(0, "", ""),
        outcome(0, "", ""),
        outcome(0, "", ""),
    ]);
    host.files.put_file(
        "checkout/grammars/tree-sitter/pins.toml",
        "[grammars.java]\nrepository = 'repo'\ncommit = 'abcd'\n",
    );
    host.files
        .put_file("scratch/vlie-grammar-java-0/src/parser.c", "parser");
    host.files
        .put_file("scratch/vlie-grammar-java-0/src/scanner.c", "scanner");
    build_parsers(&mut host, Path::new("checkout"), Path::new("output")).unwrap();
    let calls = host.calls.calls();
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[1].program, "git");
    assert!(calls[1].args.iter().any(|arg| arg == "repo"));
    assert!(calls[1].args.iter().any(|arg| arg == "abcd"));
    assert_eq!(calls[3].program, "cc");
    assert!(
        calls[3]
            .args
            .iter()
            .any(|arg| arg == Path::new("scratch/vlie-grammar-java-0/src/scanner.c").as_os_str())
    );
    assert_eq!(
        calls[3].args.last().unwrap(),
        Path::new("output/parser/vlie_java.so").as_os_str()
    );
    assert!(calls.iter().all(|call| call.limit.is_none()));
}

#[test]
fn a_failed_grammar_fetch_stops_before_compilation() {
    let mut host = TestHost::new([outcome(0, "", ""), outcome(1, "", "")]);
    host.files.put_file(
        "checkout/grammars/tree-sitter/pins.toml",
        "[grammars.java]\nrepository = 'repo'\ncommit = 'abcd'\n",
    );
    let error = build_parsers(&mut host, Path::new("checkout"), Path::new("output")).unwrap_err();
    assert!(error.to_string().contains("git fetch"));
    assert_eq!(host.calls.calls().len(), 2);
}

#[test]
fn neovim_treesitter_requires_its_parsers_and_plugins() {
    let mut host = TestHost::new([]);
    host.environment
        .insert("VLIE_TEST_REQUIRE".to_owned(), "1".into());
    for parsers in [false, true] {
        if parsers {
            host.environment
                .insert("VLIE_TEST_PARSERS".to_owned(), "parsers".into());
        }
        assert_eq!(
            run_specs(
                &mut host,
                Path::new("checkout"),
                &selection(&["test_treesitter"])
            )
            .unwrap(),
            ExitCode::FAILURE
        );
    }
    assert!(host.calls.calls().is_empty());
}

#[test]
fn neovim_settings_check_reads_the_schema_from_the_built_server() {
    let mut host = TestHost::new([outcome(0, SCHEMA, "")]);
    host.environment
        .insert("VLIE_TEST_BINARY".to_owned(), "bin/vlie".into());
    for (path, text) in [
        ("editors/vscode/schema/settings.schema.json", SCHEMA),
        ("editors/neovim/lua/vlie/settings.lua", SETTINGS),
        ("editors/vscode/package.json", MANIFEST),
    ] {
        host.files.put_file(Path::new("checkout").join(path), text);
    }
    assert_eq!(
        run_specs(
            &mut host,
            Path::new("checkout"),
            &selection(&["test_settings_schema"])
        )
        .unwrap(),
        ExitCode::SUCCESS
    );
    assert_eq!(host.calls.calls()[0].args, ["lsp", "--settings-schema"]);
}

#[test]
fn java_home_override_and_absence_do_not_start_java() {
    let tools = Tools {
        nvim: Some(PathBuf::from("nvim")),
        server: None,
    };
    for home in [Some("custom-jdk"), None] {
        let mut host = TestHost::new([outcome(0, "SPEC-DONE 2", "")]);
        if let Some(home) = home {
            host.environment.insert("JAVA_HOME".to_owned(), home.into());
        }
        assert!(
            run_spec(
                &mut host,
                Path::new("checkout"),
                Prerequisites::Optional,
                &tools,
                spec("unit", false)
            )
            .is_ok()
        );
        assert_eq!(host.calls.calls().len(), 1);
        assert_eq!(
            host.calls.calls()[0].environment("JAVA_HOME"),
            home.map(std::ffi::OsStr::new)
        );
        assert_eq!(host.lookups.borrow().len(), usize::from(home.is_none()));
    }
}

#[test]
fn nonzero_java_status_and_substring_completion_are_rejected() {
    let tools = Tools {
        nvim: Some(PathBuf::from("nvim")),
        server: None,
    };
    let mut host = TestHost::new([outcome(1, "", "java.home = /jdk")]);
    host.programs
        .insert("java".to_owned(), PathBuf::from("java"));
    assert!(
        run_spec(
            &mut host,
            Path::new("checkout"),
            Prerequisites::Optional,
            &tools,
            spec("unit", false)
        )
        .unwrap_err()
        .to_string()
        .contains("java -version")
    );
    let mut host = TestHost::new([outcome(0, "not SPEC-DONE", "")]);
    assert!(
        run_spec(
            &mut host,
            Path::new("checkout"),
            Prerequisites::Optional,
            &tools,
            spec("unit", false)
        )
        .is_err()
    );
}

#[test]
fn neovim_and_server_discovery_use_explicit_overrides_then_workspace_fallbacks() {
    let root = Path::new("checkout");
    let binary_name = format!("vlie{}", std::env::consts::EXE_SUFFIX);
    for (explicit, debug_available, expected_profile) in [
        (true, true, "explicit"),
        (false, true, "debug"),
        (false, false, "release"),
    ] {
        let mut host = TestHost::new([outcome(0, "SPEC-DONE", "")]);
        host.environment
            .insert("JAVA_HOME".to_owned(), "jdk".into());
        host.programs
            .insert("nvim".to_owned(), PathBuf::from("bin/nvim"));
        let release = root.join("target/release").join(&binary_name);
        host.files.put_file(&release, "server");
        let debug = root.join("target/debug").join(&binary_name);
        if debug_available {
            host.files.put_file(&debug, "server");
        }
        if explicit {
            host.environment
                .insert("VLIE_TEST_NVIM".to_owned(), "custom/nvim".into());
            host.environment
                .insert("VLIE_TEST_BINARY".to_owned(), "explicit/vlie".into());
        } else {
            host.environment
                .insert("VLIE_TEST_NVIM".to_owned(), "".into());
            host.environment
                .insert("VLIE_TEST_BINARY".to_owned(), "".into());
        }
        assert_eq!(
            run_specs(&mut host, root, &selection(&["test_client"])).unwrap(),
            ExitCode::SUCCESS
        );
        let call = &host.calls.calls()[0];
        assert_eq!(
            call.program,
            if explicit { "custom/nvim" } else { "bin/nvim" }
        );
        let expected = match expected_profile {
            "explicit" => PathBuf::from("explicit/vlie"),
            "debug" => debug,
            _ => release,
        };
        assert_eq!(
            call.environment("VLIE_TEST_BINARY"),
            Some(expected.as_os_str())
        );
        assert_eq!(
            std::env::split_paths(call.environment("PATH").unwrap()).next(),
            expected.parent().map(Path::to_owned)
        );
        assert_eq!(host.lookups.borrow().len(), usize::from(!explicit));
    }
}

#[test]
fn a_java_launcher_without_a_home_property_does_not_insert_an_empty_override() {
    let tools = Tools {
        nvim: Some(PathBuf::from("nvim")),
        server: None,
    };
    for properties in ["no home property", "java.home =    "] {
        let mut host = TestHost::new([outcome(0, "", properties), outcome(0, "SPEC-DONE", "")]);
        host.programs
            .insert("java".to_owned(), PathBuf::from("java"));
        run_spec(
            &mut host,
            Path::new("checkout"),
            Prerequisites::Optional,
            &tools,
            spec("unit", false),
        )
        .unwrap();
        assert_eq!(host.calls.calls().len(), 2);
        assert_eq!(host.calls.calls()[1].environment("JAVA_HOME"), None);
    }
}

#[test]
fn neovim_e2e_uses_the_default_fixture_and_release_binary_directories() {
    let last = "Vlie dependency navigation and the deliberate diagnostic arrived";
    let mut host = TestHost::new([outcome(0, last, ""), outcome(0, last, "")]);
    let root = Path::new("checkout");
    host.files
        .put_directory(root.join("editors/vscode/test/e2e/maven"));
    host.files
        .put_directory(root.join("editors/vscode/test/e2e/gradle"));
    run_e2e(&mut host, root).unwrap();
    assert_eq!(host.calls.calls().len(), 2);
    for call in host.calls.calls() {
        assert_eq!(call.program, "nvim");
        assert_eq!(
            std::env::split_paths(call.environment("PATH").unwrap()).next(),
            Some(root.join("target/release"))
        );
    }
}

#[test]
fn a_grammar_without_parser_source_and_a_failed_compiler_are_rejected() {
    for missing in [true, false] {
        let mut host = TestHost::new([
            outcome(0, "", ""),
            outcome(0, "", ""),
            outcome(0, "", ""),
            outcome(1, "", ""),
        ]);
        host.files.put_file(
            "checkout/grammars/tree-sitter/pins.toml",
            "[grammars.java]\nrepository = 'repo'\ncommit = 'abcd'\n",
        );
        if !missing {
            host.files
                .put_file("scratch/vlie-grammar-java-0/src/parser.c", "parser");
        }
        let error =
            build_parsers(&mut host, Path::new("checkout"), Path::new("output")).unwrap_err();
        assert!(
            error
                .to_string()
                .contains(if missing { "no parser.c" } else { "cc failed" })
        );
        assert_eq!(host.calls.calls().len(), if missing { 3 } else { 4 });
    }
}

#[test]
fn manifest_checks_reject_commented_out_definitions_and_invalid_enums() {
    let wrong_version = format!(
        "-- {}\nreturn 'wrong'",
        VERSION
            .lines()
            .find(|line| line.starts_with("return "))
            .unwrap()
    );
    assert!(check_version(CARGO, &wrong_version).is_err());
    let lua = "M.schema = {\n-- ['a'] = 'boolean',\n  ['b'] = 'table',\n}\n";
    let found = lua_table(lua, "schema").unwrap();
    assert!(!found.contains_key("a"));
    assert!(found.contains_key("b"));
    assert!(lua_table("M.schema = {\n  ['a'] = { 'x', 7 },\n}\n", "schema").is_err());
    assert!(lua_table("M.schema = {\n  ['a'] = function() end,\n}\n", "schema").is_err());
}

#[test]
fn settings_schema_errors_distinguish_missing_types_and_non_string_enums() {
    for (schema, expected) in [
        ("{\"properties\":{\"vlie.x\":{}}}", "no type"),
        (
            "{\"properties\":{\"vlie.x\":{\"type\":\"string\",\"enum\":[7]}}}",
            "non-string enum",
        ),
        ("{}", "without properties"),
    ] {
        let source = SettingsSources {
            server: schema,
            vscode_schema: schema,
            lua: "M.schema = {\n  ['x'] = 'string',\n}\n",
            manifest: "{}",
        };
        assert!(
            check_settings(source)
                .unwrap_err()
                .to_string()
                .contains(expected)
        );
    }
}

const PINS: &str = include_str!("../../../../../grammars/tree-sitter/pins.toml");
const LUA_PINS: &str = include_str!("../../../../../editors/neovim/lua/vlie/pins.lua");
const CARGO: &str = include_str!("../../../../../Cargo.toml");
const VERSION: &str = include_str!("../../../../../editors/neovim/lua/vlie/version.lua");
const LEGEND: &str = include_str!("../../../../../crates/ide/vlie-ide-semantic-tokens/src/lib.rs");
const HIGHLIGHTS: &str = include_str!("../../../../../editors/neovim/lua/vlie/highlights.lua");
const HELP: &str = include_str!("../../../../../editors/neovim/doc/vlie.txt");
const SCHEMA: &str = include_str!("../../../../../editors/vscode/schema/settings.schema.json");
const SETTINGS: &str = include_str!("../../../../../editors/neovim/lua/vlie/settings.lua");
const MANIFEST: &str = include_str!("../../../../../editors/vscode/package.json");

fn settings(lua: &str) -> SettingsSources<'_> {
    SettingsSources {
        server: SCHEMA,
        vscode_schema: SCHEMA,
        lua,
        manifest: MANIFEST,
    }
}

#[test]
fn the_plugin_repeats_the_grammar_pins() {
    check_grammar_pins(PINS, LUA_PINS).unwrap();
}

#[test]
fn the_plugin_returns_the_workspace_version() {
    check_version(CARGO, VERSION).unwrap();
}

#[test]
fn the_legend_has_highlight_links() {
    check_semantic_legend(LEGEND, HIGHLIGHTS, HELP).unwrap();
}

#[test]
fn the_settings_tables_match_the_schema_and_the_manifest() {
    check_settings(settings(SETTINGS)).unwrap();
}

#[test]
fn a_moved_pin_or_version_fails() {
    let commit = PINS
        .lines()
        .find_map(|line| line.strip_prefix("commit = \""))
        .expect("a pinned commit")
        .trim_end_matches('"');
    let moved = PINS.replace(commit, &"0".repeat(40));
    assert!(check_grammar_pins(&moved, LUA_PINS).is_err());
    let version = Regex::new(r"return '[^']+'")
        .unwrap()
        .replace(VERSION, "return '0.0.0-other'");
    assert!(check_version(CARGO, &version).is_err());
}

#[test]
fn a_changed_setting_kind_fails() {
    let changed = SETTINGS.replacen("'boolean'", "'string'", 1);
    assert!(check_settings(settings(&changed)).is_err());
}

#[test]
fn a_legend_entry_without_a_link_fails() {
    let unlinked = Regex::new(r"\['@lsp\.(type|mod)\.[A-Za-z]+'\]")
        .unwrap()
        .replace_all(HIGHLIGHTS, "['@lsp.gone']");
    assert!(check_semantic_legend(LEGEND, &unlinked, HELP).is_err());
}

#[test]
fn bad_or_missing_manifest_inputs_fail() {
    for (pins, lua) in [
        ("", LUA_PINS),
        (
            "[grammars.lang]\nrepository = 'repo'",
            "lang = {\n  url = 'repo',\n  }",
        ),
    ] {
        assert!(check_grammar_pins(pins, lua).is_err());
    }
    assert!(check_version("[broken", VERSION).is_err());
    assert!(check_version("", VERSION).is_err());
    assert!(check_semantic_legend("", HIGHLIGHTS, HELP).is_err());
    assert!(check_semantic_legend(LEGEND, HIGHLIGHTS, "").is_err());
    assert!(
        check_settings(SettingsSources {
            server: "invalid",
            ..settings(SETTINGS)
        })
        .is_err()
    );
    assert!(
        check_settings(SettingsSources {
            vscode_schema: "{}",
            ..settings(SETTINGS)
        })
        .is_err()
    );
    assert!(
        check_settings(SettingsSources {
            manifest: "{}",
            ..settings(SETTINGS)
        })
        .is_err()
    );
}

#[test]
fn a_duplicate_lua_setting_is_rejected_even_with_matching_types() {
    let lua = "M.schema = {\n  ['a'] = 'boolean',\n  ['a'] = 'boolean',\n}\n";
    assert!(
        lua_table(lua, "schema")
            .unwrap_err()
            .to_string()
            .contains("duplicate setting a")
    );
    assert!(lua_table(lua, "missing").is_err());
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
