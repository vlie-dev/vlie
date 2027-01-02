// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_xtask_editor_checks::editor_test::emacs::check_configuration;

const ELISP: &str = include_str!("../../../../../editors/emacs/vlie.el");

#[test]
fn the_repository_configuration_passes() {
    check_configuration(ELISP).unwrap();
}

#[test]
fn a_missing_item_or_unbalanced_parenthesis_fails() {
    for (broken, expected) in [
        (
            ELISP.replace("vlie-eglot-server", "other"),
            "vlie-eglot-server",
        ),
        (format!("{ELISP}("), "`(`"),
    ] {
        let error = check_configuration(&broken).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn every_required_entry_is_checked() {
    for item in [
        "java-mode",
        "kotlin-mode",
        "lsp-register-client",
        "eglot-server-programs",
        "\"vlie\" \"lsp\"",
        "\"vlie\" \"sync\"",
        "eglot-reconnect",
        "lsp-workspace-restart",
        "(defun vlie-restart",
        "(vlie-restart)",
        "vlie-eglot-server",
        "\"vlie/inputRequest\"",
        "(eql vlie/inputRequest)",
        "vlieInputRequest",
    ] {
        assert!(
            check_configuration(&ELISP.replace(item, "missing")).is_err(),
            "{item}"
        );
    }
}
#[test]
fn emacs_balancing_ignores_comments_and_strings_but_rejects_bad_nesting() {
    assert!(check_configuration(&format!("; ) ignored\n{ELISP}\n(message \"(\")")).is_ok());
    assert!(check_configuration(&format!(")({ELISP}")).is_err());
    assert!(check_configuration(&format!("{ELISP}\n\"")).is_err());
    let removed = ELISP.replace("vlie-eglot-server", "other");
    assert!(check_configuration(&format!("{removed}\n; vlie-eglot-server")).is_err());
}

#[test]
fn emacs_missing_prerequisites_skip_or_fail_under_required_policy() {
    use super::host::{TestHost, selection};
    use std::{path::Path, process::ExitCode};
    use vlie_xtask_editor_checks::editor_test::emacs::run_tests;
    let mut host = TestHost::new([]);
    let root = Path::new("checkout");
    for name in ["test_eglot_input_request", "test_lsp_mode_input_request"] {
        assert_eq!(
            run_tests(&mut host, root, &selection(&[name])).unwrap(),
            ExitCode::SUCCESS
        );
    }
    host.environment
        .insert("VLIE_TEST_REQUIRE".to_owned(), "1".into());
    for name in ["test_eglot_input_request", "test_lsp_mode_input_request"] {
        assert_eq!(
            run_tests(&mut host, root, &selection(&[name])).unwrap(),
            ExitCode::FAILURE
        );
    }
    assert!(host.calls.calls().is_empty());
}

#[test]
fn emacs_runs_ert_with_sorted_plugins_and_requires_exactly_one_success() {
    use super::host::{TestHost, outcome, selection};
    use std::{
        path::{Path, PathBuf},
        process::ExitCode,
        time::Duration,
    };
    use vlie_xtask_core::filesystem::ReadFileSystem;
    use vlie_xtask_core::filesystem::effects::FileSystem;
    use vlie_xtask_editor_checks::editor_test::emacs::run_tests;
    for (code, stderr, status) in [
        (0, "Ran 1 tests, 1 results as expected", ExitCode::SUCCESS),
        (1, "Ran 1 tests, 1 results as expected", ExitCode::FAILURE),
        (0, "Ran 0 tests", ExitCode::FAILURE),
    ] {
        let mut host = TestHost::new([outcome(code, "", stderr)]);
        host.environment
            .insert("VLIE_TEST_EMACS".to_owned(), "custom/emacs".into());
        host.environment
            .insert("VLIE_TEST_PLUGINS".to_owned(), "plugins".into());
        host.files.put_directory("plugins/z");
        host.files.put_directory("plugins/a");
        assert_eq!(
            run_tests(
                &mut host,
                Path::new("checkout"),
                &selection(&["test_lsp_mode_input_request"])
            )
            .unwrap(),
            status
        );
        let call = &host.calls.calls()[0];
        assert_eq!(call.program, "custom/emacs");
        assert_eq!(call.limit, Some(Duration::from_secs(120)));
        assert_eq!(call.cwd.as_deref(), Some(Path::new("scratch/vlie-emacs-0")));
        let plugins: Vec<_> = call
            .args
            .iter()
            .filter(|arg| arg.to_string_lossy().starts_with("plugins"))
            .collect();
        assert_eq!(
            plugins,
            [
                &PathBuf::from("plugins").join("a").into_os_string(),
                &PathBuf::from("plugins").join("z").into_os_string()
            ]
        );
        assert_eq!(
            call.environment("VLIE_TEST_XTASK").unwrap(),
            "tools/xtask with spaces"
        );
        let launcher = Path::new("scratch/vlie-emacs-0/vlie");
        assert!(host.files.executable(launcher));
        assert!(
            host.files
                .read_text(launcher)
                .unwrap()
                .contains("$VLIE_TEST_XTASK")
        );
    }
}
#[test]
fn emacs_falls_back_to_path_and_eglot_needs_no_plugin_directory() {
    use super::host::{TestHost, outcome, selection};
    use std::{
        path::{Path, PathBuf},
        process::ExitCode,
    };
    use vlie_xtask_editor_checks::editor_test::emacs::run_tests;

    let mut host = TestHost::new([outcome(0, "", "Ran 1 tests, 1 results as expected")]);
    host.environment
        .insert("VLIE_TEST_EMACS".to_owned(), "".into());
    host.environment
        .insert("VLIE_TEST_PLUGINS".to_owned(), "".into());
    host.programs
        .insert("emacs".to_owned(), PathBuf::from("bin/emacs"));
    assert_eq!(
        run_tests(
            &mut host,
            Path::new("checkout"),
            &selection(&["test_eglot_input_request"])
        )
        .unwrap(),
        ExitCode::SUCCESS
    );
    assert_eq!(&*host.lookups.borrow(), &["emacs"]);
    let call = &host.calls.calls()[0];
    assert_eq!(call.program, "bin/emacs");
    assert_eq!(call.args.iter().filter(|arg| *arg == "-L").count(), 1);
    assert!(
        call.args
            .iter()
            .any(|arg| arg.to_string_lossy().contains("vlie-eglot-input-request"))
    );
}

#[test]
fn unreadable_plugin_directory_prevents_emacs_from_starting() {
    use super::host::{TestHost, selection};
    use std::{path::Path, process::ExitCode};
    use vlie_xtask_editor_checks::editor_test::emacs::run_tests;

    let mut host = TestHost::new([]);
    host.environment
        .insert("VLIE_TEST_EMACS".to_owned(), "custom/emacs".into());
    host.environment
        .insert("VLIE_TEST_PLUGINS".to_owned(), "missing-plugins".into());
    assert_eq!(
        run_tests(
            &mut host,
            Path::new("checkout"),
            &selection(&["test_lsp_mode_input_request"])
        )
        .unwrap(),
        ExitCode::FAILURE
    );
    assert!(host.calls.calls().is_empty());
}
