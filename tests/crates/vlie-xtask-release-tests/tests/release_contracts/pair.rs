// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask_release::release::pair::*;

    #[test]
    fn a_build_id_is_a_string_that_is_not_empty() {
        assert_eq!(build_id(r#"{"build_id":"a"}"#).as_deref(), Some("a"));
        for json in [r#"{"build_id":""}"#, r#"{"build_id":1}"#, "{}", "vlie"] {
            assert_eq!(build_id(json), None, "{json}");
        }
    }

    #[test]
    fn an_interpreter_or_a_library_makes_a_binary_dynamic() {
        let library = " 0x0000000000000001 (NEEDED)  Shared library: [libc.so.6]";
        let interpreter = "  INTERP         0x000318 0x0000000000000318";
        assert_eq!(dynamic_dependency("  LOAD 0x0", "  (FLAGS_1) PIE"), None);
        assert_eq!(
            dynamic_dependency("  LOAD 0x0", library),
            Some(library.trim())
        );
        assert_eq!(
            dynamic_dependency(interpreter, ""),
            Some(interpreter.trim())
        );
        assert_eq!(dynamic_dependency("  LOAD", "  NEEDEDNESS"), None);
    }
}

use std::path::Path;

use vlie_xtask_release::release::pair::{check_static_with, verify_with};

use super::ports::{ScriptedCommands, output};

#[test]
fn pair_verification_checks_both_cli_version_forms_and_build_ids() {
    let mut io = ScriptedCommands::new([
        output(0, "vlie 1.2.3\n", ""),
        output(0, "vlie 1.2.3\n", ""),
        output(0, r#"{"build_id":"same"}"#, ""),
        output(0, "same\n", ""),
    ]);
    verify_with(&mut io, Path::new("vlie"), Path::new("vlied"), "1.2.3").unwrap();
    let calls = io.calls();
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[0].args, ["version"]);
    assert_eq!(calls[1].args, ["--version"]);
    assert_eq!(calls[2].args, ["version", "--json"]);
    assert_eq!(calls[3].args, ["--build-id"]);
    for call in &calls[..3] {
        assert_eq!(call.program, "vlie");
    }
    assert_eq!(calls[3].program, "vlied");
}

#[test]
fn pair_verification_stops_on_command_failure_version_mismatch_and_invalid_build_id() {
    for (steps, reason) in [
        (vec![output(1, "", "")], "vlie version failed"),
        (vec![output(0, "vlie other", "")], "expected 'vlie 1.2.3'"),
        (
            vec![output(0, "vlie 1.2.3", ""), output(1, "", "")],
            "vlie --version failed",
        ),
        (
            vec![output(0, "vlie 1.2.3", ""), output(0, "vlie other", "")],
            "expected 'vlie 1.2.3'",
        ),
        (
            vec![
                output(0, "vlie 1.2.3", ""),
                output(0, "vlie 1.2.3", ""),
                output(1, "", ""),
            ],
            "vlie version --json failed",
        ),
        (
            vec![
                output(0, "vlie 1.2.3", ""),
                output(0, "vlie 1.2.3", ""),
                output(0, "{}", ""),
            ],
            "reported no build ID",
        ),
        (
            vec![
                output(0, "vlie 1.2.3", ""),
                output(0, "vlie 1.2.3", ""),
                output(0, r#"{"build_id":"same"}"#, ""),
                output(1, "", ""),
            ],
            "vlied --build-id failed",
        ),
        (
            vec![
                output(0, "vlie 1.2.3", ""),
                output(0, "vlie 1.2.3", ""),
                output(0, r#"{"build_id":"same"}"#, ""),
                output(0, "other", ""),
            ],
            "expected 'same'",
        ),
    ] {
        let count = steps.len();
        let mut io = ScriptedCommands::new(steps);
        let err = verify_with(&mut io, Path::new("vlie"), Path::new("vlied"), "1.2.3").unwrap_err();
        assert!(err.to_string().contains(reason), "{err:#}");
        assert_eq!(io.calls().len(), count);
    }
}

#[test]
fn static_check_inspects_both_tables_of_each_binary_and_stops_at_dynamic_dependency() {
    let mut io = ScriptedCommands::new((0..4).map(|_| output(0, "LOAD\n", "")));
    check_static_with(&mut io, &["vlie".into(), "vlied".into()]).unwrap();
    assert_eq!(io.calls()[0].args, ["-lW", "vlie"]);
    assert_eq!(io.calls()[1].args, ["-dW", "vlie"]);
    assert_eq!(io.calls()[2].args, ["-lW", "vlied"]);
    assert_eq!(io.calls()[3].args, ["-dW", "vlied"]);
    for (steps, reason) in [
        (
            vec![output(0, "INTERP", ""), output(0, "", "")],
            "dynamic dependency: INTERP",
        ),
        (
            vec![output(0, "", ""), output(0, "NEEDED", "")],
            "dynamic dependency: NEEDED",
        ),
        (vec![output(1, "", "")], "readelf failed"),
        (vec![output(0, "", ""), output(1, "", "")], "readelf failed"),
    ] {
        let count = steps.len();
        let mut io = ScriptedCommands::new(steps);
        assert!(
            check_static_with(&mut io, &["vlie".into(), "vlied".into()])
                .unwrap_err()
                .to_string()
                .contains(reason)
        );
        assert_eq!(io.calls().len(), count);
    }
}

#[test]
fn command_capture_rejects_non_utf8_and_start_failure() {
    use vlie_xtask_release::release::commands::capture;
    let mut io =
        ScriptedCommands::new([output(0, [0xff], ""), Err(anyhow::anyhow!("spawn failed"))]);
    let mut command = std::process::Command::new("external");
    assert!(
        capture(&mut io, &mut command)
            .unwrap_err()
            .to_string()
            .contains("printed no UTF-8")
    );
    let err = capture(&mut io, &mut command).unwrap_err();
    assert_eq!(err.to_string(), "running external");
    assert_eq!(err.root_cause().to_string(), "spawn failed");
}
