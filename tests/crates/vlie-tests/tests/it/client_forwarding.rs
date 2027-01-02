// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use clap::Parser as _;

use vlie::cli::{Cli, Commands};
use vlie::client::{Forwarding, at_address, call_at, format_connect_error};
use vlie::terminal::TerminalState;
use vlie_ipc::Address;

fn forwarding(args: &[&str]) -> Option<Forwarding> {
    let cli = Cli::try_parse_from(args).expect("a valid command line");
    Forwarding::of_command(cli.command.as_ref().expect("a command"))
}

/// Input that belongs to the surrounding script, as in
/// `while read f; do vlie check "$f"; done`, stays unread.
#[test]
fn only_a_command_that_reads_input_takes_it() {
    for (args, reads_input) in [
        (&["vlie", "check"][..], false),
        (&["vlie", "check", "--stdin", "--language", "java"], true),
        (&["vlie", "fmt"], false),
        (&["vlie", "fmt", "--stdin", "--language", "java"], true),
        (&["vlie", "run", "deprecated-callers"], false),
        (&["vlie", "eval", "1"], false),
        (&["vlie", "def", "A"], false),
        (&["vlie", "type-def", "A"], false),
        (&["vlie", "impls", "A"], false),
        (&["vlie", "refs", "A"], false),
        (&["vlie", "hierarchy", "A", "--type"], false),
        (&["vlie", "symbols", "A"], false),
        (&["vlie", "outline", "A.java"], false),
        (&["vlie", "hover", "A"], false),
        (&["vlie", "type-at", "A"], false),
        (&["vlie", "sync"], false),
        (&["vlie", "trust"], false),
        (&["vlie", "lsp"], true),
        (&["vlie", "mcp"], true),
    ] {
        let forwarding = forwarding(args).unwrap_or_else(|| panic!("{args:?} is forwarded"));
        assert_eq!(forwarding.reads_input(), reads_input, "{args:?}");
    }
}

#[test]
fn a_command_without_analysis_starts_no_daemon() {
    for args in [
        &["vlie", "check", "--list-groups"][..],
        &["vlie", "init"],
        &["vlie", "doctor"],
        &["vlie", "version"],
        &["vlie", "lsp", "--settings-schema"],
    ] {
        assert_eq!(forwarding(args), None, "{args:?}");
    }
}

/// REQ-6222: a daemon elsewhere gets no environment, and `NO_COLOR`
/// turns the terminal off.
#[test]
fn a_call_to_an_address_carries_no_environment() {
    for (stdout_tty, stderr_tty, no_color, terminal) in [
        (true, true, false, true),
        (true, false, true, false),
        (false, true, false, false),
    ] {
        let state = TerminalState {
            stdout_tty,
            stderr_tty,
            no_color,
        };
        let call = call_at(&["check".into()], &[], "/project".into(), state);
        assert_eq!(call.stdout_terminal, terminal, "{stdout_tty} {no_color}");
        assert_eq!(call.stderr_terminal, stderr_tty, "{stderr_tty}");
        assert!(call.environment.is_empty() && call.engine.is_empty());
        assert_eq!(call.umask, None);
    }
}

#[test]
fn remote_connect_errors_surface_token_and_address_guidance() {
    let addr: Address = "tcp://127.0.0.1:9999".parse().unwrap();
    let closed = format_connect_error(&addr, &vlie_ipc::Error::Closed);
    assert!(closed.contains("is the token right?"), "{closed}");

    let no_token = format_connect_error(&addr, &vlie_ipc::Error::NoToken);
    assert!(
        no_token.contains(vlie_ipc::TOKEN_VAR) && no_token.contains("--token-file"),
        "{no_token}"
    );

    let invalid = format_connect_error(&addr, &vlie_ipc::Error::InvalidFrame);
    assert!(
        invalid.contains("cannot connect to the daemon"),
        "{invalid}"
    );

    let bad = at_address(
        "not-a-scheme://x",
        None,
        &[],
        &["check".into()],
        Forwarding::of_command(&Commands::Trust {
            revoke: None,
            grant: None,
        })
        .unwrap(),
        TerminalState::new(false, None),
    )
    .expect_err("invalid address must fail");
    assert!(bad.starts_with("vlie: "), "{bad}");
}

#[test]
fn dispatch_path_mappings_require_a_forwarded_command_and_prefer_flags() {
    use vlie::client::path_map;
    let cli = |args: &[&str]| Cli::try_parse_from(args).unwrap();
    let check = cli(&["vlie", "check"]);
    let forwarding = Forwarding::of_command(check.command.as_ref().unwrap());
    assert!(path_map(&check, forwarding, || None).unwrap().is_empty());
    assert_eq!(
        path_map(&check, forwarding, || Some(
            "/client:/server;/lib:/remote-lib".into()
        ))
        .unwrap()
        .as_ref(),
        ["/client:/server", "/lib:/remote-lib"]
    );
    let explicit = cli(&["vlie", "--path-map", "/local:/remote", "check"]);
    assert_eq!(
        path_map(&explicit, forwarding, || panic!(
            "flag must skip environment lookup"
        ))
        .unwrap()
        .as_ref(),
        ["/local:/remote"]
    );
    assert_eq!(
        path_map(&explicit, None, || panic!(
            "local command must skip environment lookup"
        ))
        .unwrap_err(),
        "--path-map requires a daemon-forwarded command"
    );
    let local = cli(&["vlie", "doctor"]);
    assert!(
        path_map(&local, None, || panic!(
            "local command must skip environment lookup"
        ))
        .unwrap()
        .is_empty()
    );
    let agent = cli(&["vlie", "--path-map", "/local:/remote", "agent", "setup"]);
    assert_eq!(
        path_map(&agent, None, || panic!("agent installs flags only"))
            .unwrap()
            .as_ref(),
        ["/local:/remote"]
    );
}

#[test]
fn explicit_daemon_address_and_opt_out_override_dispatch() {
    use vlie::client::{address, daemon_state};
    assert_eq!(address(Some("")).as_deref(), Some(""));
    assert_eq!(
        address(Some("tcp://localhost:9000")).as_deref(),
        Some("tcp://localhost:9000")
    );
    assert_eq!(daemon_state(Some("tcp://localhost:9000")), "remote");
    let cli = Cli::try_parse_from(["vlie", "--no-daemon", "check"]).unwrap();
    assert_eq!(Forwarding::of(&cli), None);
}
