// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_xtask_editor_checks::editor_test::helix::check_configuration;

const CONFIG: &str = include_str!("../../../../../editors/helix/languages.toml");

#[test]
fn the_repository_configuration_passes() {
    check_configuration(CONFIG).unwrap();
}

#[test]
fn a_changed_server_command_fails() {
    let text = CONFIG.replace("args = [\"lsp\"]", "args = [\"serve\"]");
    assert!(check_configuration(&text).is_err());
}

#[test]
fn a_language_with_another_server_fails() {
    let text = CONFIG.replacen(
        "language-servers = [\"vlie\"]",
        "language-servers = [\"other\"]",
        1,
    );
    assert!(check_configuration(&text).is_err());
}

#[test]
fn a_missing_java_formatter_fails() {
    let text = CONFIG
        .lines()
        .filter(|line| !line.starts_with("formatter"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        check_configuration(&text)
            .unwrap_err()
            .to_string()
            .contains("no formatter")
    );
}

#[test]
fn invalid_toml_and_missing_server_are_rejected() {
    assert!(
        check_configuration("[broken")
            .unwrap_err()
            .to_string()
            .contains("parsing")
    );
    assert!(
        check_configuration("")
            .unwrap_err()
            .to_string()
            .contains("no [language-server.vlie]")
    );
}

#[test]
fn unexpected_language_and_extra_server_options_are_rejected() {
    for (from, to) in [
        ("name = \"kotlin\"", "name = \"python\""),
        ("command = \"vlie\"", "command = \"vlie\"\nextra = true"),
    ] {
        let changed = CONFIG.replacen(from, to, 1);
        assert_ne!(changed, CONFIG);
        assert!(check_configuration(&changed).is_err());
    }
}
#[test]
fn selected_helix_configuration_is_checked_without_an_editor() {
    use super::host::{TestHost, selection};
    use std::{path::Path, process::ExitCode};
    use vlie_xtask_editor_checks::editor_test::helix::run_tests;
    let mut host = TestHost::new([]);
    assert_eq!(
        run_tests(&mut host, Path::new("checkout"), &selection(&[])).unwrap(),
        ExitCode::FAILURE
    );
    host.files
        .put_file("checkout/editors/helix/languages.toml", CONFIG);
    assert_eq!(
        run_tests(&mut host, Path::new("checkout"), &selection(&[])).unwrap(),
        ExitCode::SUCCESS
    );
    assert!(host.calls.calls().is_empty());
}
