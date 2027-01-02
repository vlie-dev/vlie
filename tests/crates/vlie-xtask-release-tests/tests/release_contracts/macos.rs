// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_xtask_release::release::macos::*;

#[test]
fn the_secrets_are_all_set_or_none_is() {
    let values = |set: usize| {
        let mut values = [const { String::new() }; 5];
        for value in &mut values[..set] {
            "secret".clone_into(value);
        }
        values
    };
    assert!(secrets(values(0)).unwrap().is_none());
    assert!(secrets(values(5)).unwrap().is_some());
    for some in 1..5 {
        let error = secrets(values(some)).err().unwrap().to_string();
        assert_eq!(
            error,
            format!("only {some} of the 5 Apple signing secrets are set")
        );
    }
}

#[test]
fn the_identity_is_the_one_of_the_team() {
    let found = "Policy: Code Signing\n  \
        1) AAAA \"Developer ID Application: Other (OTHERTEAM)\"\n  \
        2) BBBB \"Apple Development: Vlie (TEAM)\"\n  \
        3) CCCC \"Developer ID Application: Vlie (TEAM)\"\n     \
        3 valid identities found\n";
    assert_eq!(identity(found, "TEAM"), Some("CCCC"));
    assert_eq!(identity(found, "NONE"), None);
    assert_eq!(identity("     0 valid identities found\n", "TEAM"), None);
}

#[test]
fn the_search_list_is_read_without_its_quotes() {
    let text = "    \"/Users/runner/Library/Keychains/login.keychain-db\"\n    \"/a b.keychain\"\n";
    assert_eq!(
        search_list(text),
        [
            "/Users/runner/Library/Keychains/login.keychain-db",
            "/a b.keychain"
        ]
    );
    assert!(search_list("").is_empty());
}

#[test]
fn a_submission_names_its_status_and_id_also_when_rejected() {
    let (status, id) = submission_result(r#"{"status":"Invalid","id":"7"}"#);
    assert_eq!(
        (status.as_deref(), id.as_deref()),
        (Some("Invalid"), Some("7"))
    );
    assert_eq!(submission_result("Error: timeout"), (None, None));
    assert_eq!(submission_result(""), (None, None));
}

#[test]
fn a_signature_needs_the_runtime_the_identity_and_a_timestamp() {
    let details = "Executable=/tmp/vlie\n\
        CodeDirectory v=20500 size=1 flags=0x10000(runtime) hashes=1+2\n\
        Authority=Developer ID Application: Vlie (TEAM)\n\
        Timestamp=1 Jan 2026 at 00:00:00\n";
    check_details(details).unwrap();
    for (part, other) in [
        ("0x10000(runtime)", "0x0(none)"),
        ("Developer ID Application", "Apple Development"),
        ("Timestamp=", "Signed Time="),
    ] {
        assert!(
            check_details(&details.replace(part, other)).is_err(),
            "{part}"
        );
    }
}

use super::ports::{ScriptedCommands, output};
use anyhow::Result;
use std::path::Path;
use std::process::{Command, ExitStatus, Output};
use std::time::Duration;
use vlie_test_mocks::xtask_effects::MemoryFileSystem;
use vlie_xtask_core::filesystem::{ReadFileSystem, effects::FileSystem};
use vlie_xtask_release::release::{commands::Commands, platforms::Platform};

struct MacMock {
    files: MemoryFileSystem,
    commands: ScriptedCommands,
}
impl MacMock {
    fn new(responses: impl IntoIterator<Item = Result<Output>>) -> Self {
        let mut files = MemoryFileSystem::default();
        files.put_directory("work");
        files.put_file("pair/vlie", b"client");
        files.put_file("pair/vlied", b"engine");
        Self {
            files,
            commands: ScriptedCommands::new(responses),
        }
    }
}
impl Commands for MacMock {
    fn status(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<ExitStatus> {
        self.commands.status(command, timeout)
    }
    fn output(&mut self, command: &mut Command, timeout: Option<Duration>) -> Result<Output> {
        self.commands.output(command, timeout)
    }
}
impl MacIo for MacMock {
    fn files(&mut self) -> &mut impl FileSystem {
        &mut self.files
    }
}
fn credentials(certificate: &str) -> [String; 5] {
    [certificate, "password", "TEAM", "account", "app-password"].map(str::to_owned)
}
fn sign(io: &mut MacMock, credentials: [String; 5]) -> Result<()> {
    sign_with(
        io,
        Platform::find("darwin-arm64").unwrap(),
        Path::new("pair"),
        Path::new("work"),
        credentials,
    )
}

fn signing_step(index: usize) -> Result<Output> {
    match index {
        0 => output(0, "secret\n", ""),
        1 => output(0, "   \"login.keychain\"\n   \"other.keychain\"\n", ""),
        8 => output(0, " 1) ABC \"Developer ID Application: Vlie (TEAM)\"\n", ""),
        16 => output(0, r#"{"status":"Accepted","id":"7"}"#, ""),
        _ => output(0, "", ""),
    }
}

#[test]
fn mac_signing_leaves_unsigned_pair_when_secrets_absent_and_rejects_partial_or_missing_input() {
    let mut io = MacMock::new([]);
    sign(&mut io, [const { String::new() }; 5]).unwrap();
    assert_eq!(
        io.files.read_text(Path::new("pair/signing")).unwrap(),
        "unsigned\n"
    );
    assert!(io.files.executable(Path::new("pair/vlie")));
    assert!(io.files.executable(Path::new("pair/vlied")));
    assert!(io.commands.calls().is_empty());
    let mut io = MacMock::new([]);
    io.files.put_file("pair/signing", b"stale");
    let mut values = credentials("Y2VydA==");
    values[2].clear();
    assert!(sign(&mut io, values).is_err());
    assert!(io.files.file_len(Path::new("pair/signing")).is_none());
    let mut io = MacMock::new([]);
    io.files.remove_file(Path::new("pair/vlied")).unwrap();
    assert!(
        sign(&mut io, [const { String::new() }; 5])
            .unwrap_err()
            .to_string()
            .contains("missing")
    );
}

#[test]
fn mac_signing_restores_keychain_and_deletes_certificate_before_notarizing_the_pair() {
    let mut io = MacMock::new((0..17).map(signing_step));
    sign(&mut io, credentials("Y2VydA==")).unwrap();
    let calls = io.commands.calls();
    assert_eq!(calls.len(), 17);
    assert_eq!(calls[0].args, ["rand", "-hex", "32"]);
    assert_eq!(
        calls[8].args[..4],
        ["find-identity", "-v", "-p", "codesigning"]
    );
    for (index, binary) in [(9, "vlie"), (11, "vlied")] {
        let file = Path::new("pair").join(binary);
        assert_eq!(
            calls[index].args[..5],
            [
                "--force",
                "--options",
                "runtime",
                "--timestamp",
                "--keychain"
            ]
        );
        assert_eq!(calls[index].args[6..8], ["--sign", "ABC"]);
        assert_eq!(calls[index].args.last().unwrap(), file.as_os_str());
        assert_eq!(
            calls[index + 1].args[..3],
            ["--verify", "--strict", "--verbose=2"]
        );
    }
    assert_eq!(
        calls[13].args,
        [
            "list-keychains",
            "-d",
            "user",
            "-s",
            "login.keychain",
            "other.keychain"
        ]
    );
    assert_eq!(calls[14].args[0], "delete-keychain");
    assert_eq!(calls[15].program, "ditto");
    assert_eq!(calls[16].args[..2], ["notarytool", "submit"]);
    assert!(calls[16].args.ends_with(
        &["--wait", "--timeout", "30m", "--output-format", "json"].map(std::ffi::OsString::from)
    ));
    assert!(
        io.files
            .file_len(Path::new("work/certificate.p12"))
            .is_none()
    );
    assert_eq!(
        io.files.read_text(Path::new("pair/signing")).unwrap(),
        "signed and notarized\n"
    );
    assert_eq!(
        io.files
            .read_bytes(Path::new("work/notarize/vlie"))
            .unwrap(),
        b"client"
    );
    assert_eq!(
        io.files
            .read_bytes(Path::new("work/notarize/vlied"))
            .unwrap(),
        b"engine"
    );
}

#[test]
fn mac_signing_cleans_up_after_every_keychain_or_signing_failure_and_never_records_success() {
    for failed in 0..15 {
        let cleanup = if (3..13).contains(&failed) {
            2
        } else if failed == 13 {
            1
        } else {
            0
        };
        let script = (0..failed)
            .map(signing_step)
            .chain([output(1, "", "")])
            .chain((0..cleanup).map(|_| output(0, "", "")));
        let mut io = MacMock::new(script);
        io.files.put_file("pair/signing", b"stale");
        assert!(
            sign(&mut io, credentials("Y2VydA==")).is_err(),
            "step {failed}"
        );
        let calls = io.commands.calls();
        assert_eq!(calls.len(), failed + 1 + cleanup);
        if failed >= 3 {
            assert_eq!(calls.last().unwrap().args[0], "delete-keychain");
        }
        assert!(io.files.file_len(Path::new("pair/signing")).is_none());
        assert!(
            io.files
                .file_len(Path::new("work/certificate.p12"))
                .is_none()
        );
    }
    let mut io = MacMock::new(
        (0..5)
            .map(signing_step)
            .chain([output(0, "", ""), output(0, "", "")]),
    );
    assert!(
        sign(&mut io, credentials("not Base64!"))
            .unwrap_err()
            .to_string()
            .contains("not Base64")
    );
    assert_eq!(
        io.commands.calls().last().unwrap().args[0],
        "delete-keychain"
    );
    let mut io = MacMock::new((0..8).map(signing_step).chain([
        output(0, "0 valid identities found", ""),
        output(0, "", ""),
        output(0, "", ""),
    ]));
    assert!(
        sign(&mut io, credentials("Y2VydA=="))
            .unwrap_err()
            .to_string()
            .contains("no Developer ID")
    );
}

#[test]
fn mac_notarization_requires_accepted_success_and_fetches_failure_log_when_submission_is_known() {
    for (code, response, expected_log) in [
        (0, r#"{"status":"Invalid","id":"7"}"#, true),
        (1, r#"{"status":"Accepted","id":"7"}"#, true),
        (1, "not-json", false),
    ] {
        let script = (0..16)
            .map(signing_step)
            .chain([output(code, response, "")])
            .chain(expected_log.then(|| output(1, "", "")));
        let mut io = MacMock::new(script);
        assert!(
            sign(&mut io, credentials("Y2VydA=="))
                .unwrap_err()
                .to_string()
                .contains("notarization")
        );
        assert!(io.files.file_len(Path::new("pair/signing")).is_none());
        assert_eq!(
            io.commands.calls().last().unwrap().args[1],
            if expected_log { "log" } else { "submit" }
        );
    }
}

const DETAILS: &str = "CodeDirectory v=20500 flags=0x10000(runtime)\nAuthority=Developer ID Application: Vlie (TEAM)\nTimestamp=1 Jan 2026";
fn signature_responses(arch: &str) -> Vec<Result<Output>> {
    let mut steps = vec![output(0, arch, "")];
    for _ in 0..2 {
        steps.extend([
            output(0, arch, ""),
            output(0, "", ""),
            output(0, "", ""),
            output(0, "", DETAILS),
            output(0, "", ""),
        ]);
    }
    steps.push(output(0, "15.2", ""));
    steps
}

#[test]
fn mac_verification_checks_architecture_quarantine_signature_and_notarization_for_both_binaries() {
    for (name, arch) in [("darwin-x64", "x86_64"), ("darwin-arm64", "arm64")] {
        let platform = Platform::find(name).unwrap();
        let binaries = [Path::new("vlie"), Path::new("vlied")];
        let mut io = ScriptedCommands::new(signature_responses(arch));
        assert_eq!(
            verify_with(&mut io, platform, &binaries, SignatureCheck::Signed, || Ok(
                42
            ))
            .unwrap(),
            format!("{arch} (macOS 15.2)")
        );
        let calls = io.calls();
        assert_eq!(calls.len(), 12);
        for (index, binary) in [(1, "vlie"), (6, "vlied")] {
            assert_eq!(calls[index].args, ["-archs", binary]);
            assert_eq!(
                calls[index + 1].args,
                [
                    "-w",
                    "com.apple.quarantine",
                    "0083;2a;Vlie verification;",
                    binary
                ]
            );
            assert_eq!(
                calls[index + 2].args,
                ["--verify", "--strict", "--verbose=2", binary]
            );
            assert_eq!(calls[index + 3].args, ["--display", "--verbose=4", binary]);
            assert_eq!(
                calls[index + 4].args,
                [
                    "--verify",
                    "--strict",
                    "--check-notarization",
                    "--test-requirement==notarized",
                    binary
                ]
            );
        }
        let mut io = ScriptedCommands::new([
            output(0, arch, ""),
            output(0, arch, ""),
            output(0, arch, ""),
            output(0, "15.2", ""),
        ]);
        verify_with(
            &mut io,
            platform,
            &binaries,
            SignatureCheck::Unsigned,
            || panic!("unsigned timestamp"),
        )
        .unwrap();
        assert_eq!(io.calls().len(), 4);
    }
}

#[test]
fn mac_verification_refuses_wrong_architecture_failed_signature_or_incomplete_details() {
    let platform = Platform::find("darwin-arm64").unwrap();
    let binaries = [Path::new("vlie"), Path::new("vlied")];
    let mut io = ScriptedCommands::new([output(0, "x86_64", "")]);
    assert!(
        verify_with(&mut io, platform, &binaries, SignatureCheck::Signed, || Ok(
            0
        ))
        .is_err()
    );
    assert_eq!(io.calls().len(), 1);
    let mut io = ScriptedCommands::new([output(0, "arm64", ""), output(0, "arm64 x86_64", "")]);
    assert!(
        verify_with(&mut io, platform, &binaries, SignatureCheck::Signed, || Ok(
            0
        ))
        .is_err()
    );
    assert_eq!(io.calls().len(), 2);
    for failed in 0..12 {
        let mut steps = signature_responses("arm64");
        steps[failed] = output(1, "", "");
        let mut io = ScriptedCommands::new(steps);
        assert!(
            verify_with(&mut io, platform, &binaries, SignatureCheck::Signed, || Ok(
                0
            ))
            .is_err()
        );
        assert_eq!(io.calls().len(), failed + 1);
    }
    for modification in [
        DETAILS.replace("runtime", "noruntime"),
        DETAILS.replace("Vlie (TEAM)", ""),
        DETAILS.replace("1 Jan 2026", ""),
    ] {
        let mut steps = signature_responses("arm64");
        steps[4] = output(0, "", modification);
        let mut io = ScriptedCommands::new(steps);
        assert!(
            verify_with(&mut io, platform, &binaries, SignatureCheck::Signed, || Ok(
                0
            ))
            .is_err()
        );
        assert_eq!(io.calls().len(), 5);
    }
}
