// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The daemon's memory budget and its exit under memory pressure
//! (`SPC-0755`).

use super::{Home, assert_checked, check, eventually, project};

/// A session past the budget gives up its database between calls, is listed
/// as hibernated, and answers its next call as it did the first.
#[test]
fn a_session_past_the_budget_is_hibernated_and_answers_again() {
    hibernates_and_answers_again("[daemon]\nmax_memory_mb = 1\n", None);
}

/// `VLIE_DAEMON_MAX_MEMORY_MB` overrides the user configuration's budget.
#[test]
fn the_environment_sets_the_budget_over_the_user_configuration() {
    hibernates_and_answers_again("[daemon]\nmax_memory_mb = 0\n", Some("1"));
}

/// Check a project under a budget of 1 MiB, which `config` or else the
/// daemon's `variable` sets, and check it again once it is hibernated.
fn hibernates_and_answers_again(config: &str, variable: Option<&str>) {
    let (home, project) = (Home::new(), project());
    home.configure(config);
    // Every call has the daemon's environment, so the daemon runs it itself.
    let vlie = || {
        let mut vlie = home.vlie();
        if let Some(mb) = variable {
            vlie.env("VLIE_DAEMON_MAX_MEMORY_MB", mb);
        }
        vlie
    };
    let hibernations = || home.log().matches("a session was hibernated").count();
    let first = check(vlie(), project.path());
    assert_checked(&first);
    eventually("the session is hibernated", || {
        list(&home)[0]["hibernated"] == true
    });
    assert_reported_as_hibernated(&home);

    let before = hibernations();
    let again = check(vlie(), project.path());
    assert_checked(&again);
    assert_eq!(again.stdout, first.stdout);
    assert_eq!(home.answered(), 2);
    // Only a session that loaded a database again can give one up again.
    eventually("the session loaded again", || hibernations() > before);
    home.only_daemon();
}

/// What `vlie daemon` `command` prints in `format`.
fn inspect(home: &Home, command: &str, format: &str) -> String {
    let output = home
        .vlie()
        .args(["daemon", command, "--format", format])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn list(home: &Home) -> serde_json::Value {
    serde_json::from_str(&inspect(home, "list", "json")).unwrap()
}

/// `status` and `list` say the session is hibernated, in text and in JSON.
fn assert_reported_as_hibernated(home: &Home) {
    let status: serde_json::Value = serde_json::from_str(&inspect(home, "status", "json")).unwrap();
    for session in [&status["sessions"][0], &list(home)[0]] {
        assert_eq!(session["hibernated"], true, "{session}");
        assert_eq!(session["busy"], false, "{session}");
        assert!(session["files"].is_null(), "{session}");
        assert!(session["memory_bytes"].is_null(), "{session}");
    }
    for command in ["status", "list"] {
        let text = inspect(home, command, "text");
        assert!(text.contains("\tcheck\thibernated\t"), "{text}");
    }
}

/// The simulated pressure source of Linux daemons.
#[cfg(target_os = "linux")]
mod pressure {
    use super::super::{hold, is_running};
    use super::*;

    /// Report `stalled` seconds of memory stalls since boot.
    fn stall(home: &Home, stalled: u64) {
        let line = format!(
            "some avg10=0.00 avg60=0.00 avg300=0.00 total={}\n",
            stalled * 1_000_000
        );
        std::fs::write(home.pressure_file(), line).unwrap();
    }

    /// Keep stalling until `holds`.
    fn stall_until(home: &Home, what: &str, mut holds: impl FnMut() -> bool) {
        let mut stalled = 0;
        eventually(what, || {
            stalled += 10;
            stall(home, stalled);
            holds()
        });
    }

    /// REQ-0765: an idle daemon exits on a warning, long before its idle time.
    #[test]
    fn an_idle_daemon_exits_under_memory_pressure() {
        let (home, project) = (Home::new(), project());
        stall(&home, 0);
        assert_checked(&check(home.vlie(), project.path()));
        let daemon = home.only_daemon();
        stall_until(&home, "the daemon exits", || !is_running(daemon));
        assert!(home.file("sock").is_none(), "its socket is gone");
        assert!(
            home.log()
                .contains("stopped, as the system reports memory pressure"),
            "{}",
            home.log()
        );
    }

    /// REQ-0765: a daemon serving a call finishes it, and exits after.
    #[test]
    fn a_busy_daemon_finishes_its_call_before_it_exits() {
        let home = Home::new();
        stall(&home, 0);
        let mut held = hold(home.vlie(), "a busy daemon under pressure");
        let daemon = home.only_daemon();
        stall_until(&home, "the daemon is warned", || {
            home.log().contains("warns of memory pressure")
        });
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert!(is_running(daemon), "it left its call: {}", home.log());

        drop(held.stdin.take());
        let output = held.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(!output.stdout.is_empty());
        eventually("the daemon exits", || !is_running(daemon));
    }

    /// Under pressure, with a client still connected, the daemon hibernates
    /// its idle sessions and serves a call that arrives.
    #[test]
    fn a_warned_daemon_hibernates_idle_sessions_and_serves_arrivals() {
        let home = Home::new();
        let (idle, arriving) = (project(), project());
        stall(&home, 0);
        assert_checked(&check(home.vlie(), idle.path()));
        let mut held = hold(home.vlie(), "arrivals under pressure");
        let daemon = home.only_daemon();
        stall_until(&home, "the idle session is hibernated", || {
            list(&home)[0]["hibernated"] == true
        });

        let answered = home.answered();
        assert_checked(&check(home.vlie(), arriving.path()));
        assert_eq!(home.answered(), answered + 1);
        assert_eq!(home.only_daemon(), daemon);

        drop(held.stdin.take());
        assert!(held.wait_with_output().unwrap().status.success());
        eventually("the daemon exits", || !is_running(daemon));
    }
}
