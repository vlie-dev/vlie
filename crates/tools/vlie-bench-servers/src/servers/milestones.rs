// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The six startup milestones of the first opened file, timed from spawn
//! (REQ-3933), each reached only when its notifications have arrived and a
//! probe has passed its check (REQ-3934). Groups A and B of the catalog.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::session::{Session, milestone_timeout, seconds};
use vlie_bench_harness::facts::check;
use vlie_bench_harness::facts::positions::{Category, Expected, Site};
use vlie_bench_harness::judge::{failure, satisfies};
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_harness::servers::Milestone;

/// How often a probe is sent again while a milestone isn't reached.
const POLL: Duration = Duration::from_millis(250);

/// The class a run plants beside the first file, with a type error on its
/// second line, so the diagnostics milestone has an error to wait for.
pub(crate) const PLANTED: &str = "VlieBenchPlanted";

/// Write the planted file beside `first` in the scratch clone, with the
/// package `first` declares, and return its path.
pub(crate) fn plant(first: &Path) -> std::io::Result<PathBuf> {
    let text = std::fs::read_to_string(first)?;
    let package = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("package "))
        .map(|p| format!("package {};\n", p.trim_end_matches(';').trim()))
        .unwrap_or_else(|| "\n".to_string());
    let path = first.with_file_name(format!("{PLANTED}.java"));
    std::fs::write(
        &path,
        format!("{package}class {PLANTED} {{\n    int value = \"text\";\n}}\n"),
    )?;
    Ok(path)
}

/// The 0-based line of the planted error.
const PLANTED_LINE: u32 = 2;

/// Open `first` and time every milestone, recording groups A and B.
pub(crate) fn run(session: &mut Session<'_>, first: &Site, planted: &Path) {
    let (spawned, initialized) = (session.spawned, session.initialized);
    // B2 and A2: the first passing syntax answer.
    let syntax = first_symbols(session, first);
    record(session, "B2", "first syntax answer", syntax, spawned);
    if let Ok(at) = syntax {
        session.record_once(
            "A2",
            "initialized to first syntax answer",
            seconds(at, initialized),
        );
        session.record_once(
            "A3",
            "first syntax answer, largest file",
            seconds(at, spawned),
        );
        session.record_once("A4", "spawn to first syntax answer", seconds(at, spawned));
    }
    // B3: the first passing semantic answer, at a call into the project.
    let semantic = session
        .facts
        .positions(Category::CallSite, 1)
        .into_iter()
        .next();
    match semantic {
        Some(site) => {
            let at = definition_passes(session, &site);
            record(session, "B3", "first semantic answer", at, spawned);
        }
        None => session.record_once_failed("B3", "first semantic answer", Outcome::NoSite),
    }
    // B4: the planted error, pulled or pushed.
    let diagnostics = first_diagnostics(session, planted);
    record(session, "B4", "first diagnostics", diagnostics, spawned);
    // B5 and B6: the description's signals, then a workspace probe.
    for (id, milestone, figure) in [
        ("B5", Milestone::Indexed, "indexed"),
        ("B6", Milestone::Settled, "settled"),
    ] {
        let at = signals_and_probe(session, milestone);
        record(session, id, figure, at, spawned);
    }
}

/// Open the file of `site` and return the instant of its first passing
/// document symbols.
pub(crate) fn first_symbols(session: &mut Session<'_>, site: &Site) -> Result<Instant, Outcome> {
    let uri = session.open(&site.file).map_err(|e| failure(&e))?;
    let mut missing = Vec::new();
    let reached = poll(session, |s| {
        let response = s.request(
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": uri}}),
        );
        passing(response, |a| {
            if let Expected::Symbols(names) = &site.expected {
                missing = check::missing_symbols(a, names);
            }
            satisfies("textDocument/documentSymbol", &site.expected, a)
        })
    });
    if reached.is_err() && !missing.is_empty() {
        // Name what the last answer lacked, so a wrong expectation in the
        // facts can be told from a server that never answers fully.
        let _ = writeln!(
            std::io::stderr(),
            "  {}: document symbols never held {} expected names, such as {:?}",
            session.desc.id,
            missing.len(),
            &missing[..missing.len().min(10)]
        );
    }
    reached
}

/// [`poll_within`] the run's milestone timeout.
fn poll(
    session: &mut Session<'_>,
    probe: impl FnMut(&mut Session<'_>) -> Result<Option<Instant>, Outcome>,
) -> Result<Instant, Outcome> {
    poll_within(session, milestone_timeout(), probe)
}

/// Send `probe` every [`POLL`] until it returns the instant of an answer
/// that passed within `limit`, the server is gone, or `limit` has passed. A
/// probe that fails for another reason than its own time is one the server
/// can't be asked again.
fn poll_within(
    session: &mut Session<'_>,
    limit: Duration,
    mut probe: impl FnMut(&mut Session<'_>) -> Result<Option<Instant>, Outcome>,
) -> Result<Instant, Outcome> {
    let deadline = Instant::now() + limit;
    loop {
        match probe(session) {
            Ok(Some(at)) if at <= deadline => return Ok(at),
            Err(outcome) if outcome != Outcome::Timeout => return Err(outcome),
            _ if Instant::now() > deadline => return Err(Outcome::Timeout),
            _ => std::thread::sleep(POLL),
        }
    }
}

/// The first-byte instant of `response` when its answer passes `check`.
fn passing(
    response: anyhow::Result<vlie_bench_harness::lsp_client::Response>,
    check: impl FnOnce(&Value) -> bool,
) -> Result<Option<Instant>, Outcome> {
    match response {
        Err(e) => Err(failure(&e)),
        Ok(r) => Ok(match &r.result {
            Ok(answer) if check(answer) => Some(r.first),
            _ => None,
        }),
    }
}

fn definition_passes(session: &mut Session<'_>, site: &Site) -> Result<Instant, Outcome> {
    let uri = session.open(&site.file).map_err(|e| failure(&e))?;
    let position = json!({"line": site.position.0, "character": site.position.1});
    poll(session, |s| {
        let response = s.request(
            "textDocument/definition",
            json!({"textDocument": {"uri": uri}, "position": position}),
        );
        passing(response, |a| {
            satisfies("textDocument/definition", &site.expected, a)
        })
    })
}

/// The instant the planted error is first reported: by pull where the server
/// offers it, else by its first `publishDiagnostics` that reports it.
fn first_diagnostics(session: &mut Session<'_>, planted: &Path) -> Result<Instant, Outcome> {
    let uri = session.open(planted).map_err(|e| failure(&e))?;
    if session.offers("diagnosticProvider") {
        return poll(session, |s| {
            let response = s.request(
                "textDocument/diagnostic",
                json!({"textDocument": {"uri": uri}}),
            );
            passing(response, |a| check::error_on_line(a, PLANTED_LINE))
        });
    }
    let deadline = Instant::now() + milestone_timeout();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let message = session.client.wait_notification(left, |m| {
            m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == uri.as_str()
        });
        match message {
            Ok(m) if check::error_on_line(&m.value["params"], PLANTED_LINE) => return Ok(m.first),
            Ok(_) => continue,
            Err(e) => return Err(failure(&e)),
        }
    }
}

/// Wait until every notification the description names for `milestone` has
/// arrived, then until a workspace-symbol probe for a type declared in
/// another file passes. A project that declares no type has no site to
/// probe.
fn signals_and_probe(session: &mut Session<'_>, milestone: Milestone) -> Result<Instant, Outcome> {
    let matchers = session
        .desc
        .readiness
        .get(&milestone)
        .cloned()
        .unwrap_or_default();
    let deadline = Instant::now() + milestone_timeout();
    let mut signalled = session.spawned;
    loop {
        let seen = session.client.notifications();
        let found: Vec<Option<Instant>> = matchers
            .iter()
            .map(|m| seen.iter().find(|n| m.matches(&n.value)).map(|n| n.first))
            .collect();
        if found.iter().all(Option::is_some) {
            signalled = found.into_iter().flatten().max().unwrap_or(signalled);
            break;
        }
        if let Some(outcome) = session.gone() {
            return Err(outcome);
        }
        if Instant::now() > deadline {
            // Name what never came and what did, so a wrong readiness entry
            // in a description can be fixed from the output.
            let unmet: Vec<String> = matchers
                .iter()
                .zip(&found)
                .filter(|(_, f)| f.is_none())
                .map(|(m, _)| format!("{} {:?}={:?}", m.method, m.pointer, m.equals))
                .collect();
            let methods: std::collections::BTreeSet<String> = session
                .client
                .notifications()
                .iter()
                .filter_map(|n| n.value["method"].as_str().map(str::to_string))
                .collect();
            let _ = writeln!(
                std::io::stderr(),
                "  {}: {milestone:?} never signalled; missing {unmet:?}; received {methods:?}",
                session.desc.id
            );
            return Err(Outcome::Timeout);
        }
        std::thread::sleep(POLL);
    }
    let target = session
        .facts
        .positions(Category::TopLevelType, 1)
        .into_iter()
        .next()
        .ok_or(Outcome::NoSite)?;
    let Expected::Target(declared) = &target.expected else {
        return Err(Outcome::NoSite);
    };
    let query = &declared.name;
    let probed = poll(session, |s| {
        let response = s.request("workspace/symbol", json!({"query": query}));
        passing(response, |a| {
            satisfies("workspace/symbol", &target.expected, a)
        })
    })?;
    Ok(probed.max(signalled))
}

fn record(
    session: &mut Session<'_>,
    id: &str,
    figure: &str,
    reached: Result<Instant, Outcome>,
    spawned: Instant,
) {
    match &reached {
        Ok(at) => {
            let _ = writeln!(
                std::io::stderr(),
                "  {} {id} {figure}: {:.2} s",
                session.desc.id,
                seconds(*at, spawned)
            );
        }
        Err(outcome) => {
            let _ = writeln!(
                std::io::stderr(),
                "  {} {id} {figure}: {}",
                session.desc.id,
                outcome.name()
            );
        }
    }
    match reached {
        Ok(at) => {
            session.record_once(id, figure, seconds(at, spawned));
            // The sampler's first reading after the milestone (REQ-3967).
            if let Some(bytes) = session.resident_after(at) {
                let memory = format!("resident memory at {figure}");
                session.record_once_in(
                    "N1",
                    &memory,
                    vlie_bench_harness::record::Unit::Bytes,
                    bytes as f64,
                );
            }
        }
        Err(outcome) => session.record_once_failed(id, figure, outcome),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::servers::session::tests::Fixture;

    /// REQ-4012: a project with no call and no type to ask for has no site,
    /// which isn't a request the server doesn't offer nor one answered at
    /// spawn.
    #[test]
    fn a_milestone_without_a_probe_has_no_site() {
        let fixture = Fixture::new(&[("A.java", "class A {}\n")], &[]);
        let first = Site {
            file: fixture.dir.path().join("A.java"),
            position: vlie_bench_harness::facts::schema::Pos(0, 0),
            expected: Expected::Symbols(vec!["A".to_string()]),
        };
        let planted = plant(&first.file).unwrap();
        let offered = json!({"diagnosticProvider": {}});
        let mut session = fixture.session(offered, |request| {
            let error = json!({"severity": 1, "range": {
                "start": {"line": PLANTED_LINE, "character": 0},
                "end": {"line": PLANTED_LINE, "character": 1}}});
            Some(Ok(match request["method"].as_str() {
                Some("textDocument/documentSymbol") => json!([{"name": "A"}]),
                _ => json!({"items": [error]}),
            }))
        });
        run(&mut session, &first, &planted);
        assert_eq!(session.outcomes("B2"), [Outcome::Passed]);
        assert_eq!(session.outcomes("B4"), [Outcome::Passed]);
        for id in ["B3", "B5", "B6"] {
            assert_eq!(session.outcomes(id), [Outcome::NoSite], "{id}");
        }
    }

    /// A server that can't be read any more never reaches a milestone, so the
    /// wait for one ends at once and not at its limit.
    #[test]
    fn a_wait_for_a_milestone_ends_when_the_server_breaks_the_framing() {
        let fixture = Fixture::new(&[], &[]);
        let mut session = fixture.broken_session();
        let reached = poll_within(&mut session, Duration::from_secs(2), |s| {
            passing(s.request("textDocument/documentSymbol", json!({})), |_| {
                true
            })
        });
        assert_eq!(reached, Err(Outcome::Error));
    }

    /// A probe may take longer than what is left of the milestone's time, and
    /// an answer after that time didn't reach it.
    #[test]
    fn a_probe_answered_after_the_limit_is_a_timeout() {
        let fixture = Fixture::new(&[], &[]);
        let mut session = fixture.session(json!({}), |_| {
            std::thread::sleep(Duration::from_millis(400));
            Some(Ok(json!([])))
        });
        let reached = poll_within(&mut session, Duration::from_millis(50), |s| {
            passing(s.request("textDocument/documentSymbol", json!({})), |_| {
                true
            })
        });
        assert_eq!(reached, Err(Outcome::Timeout));
    }

    #[test]
    fn the_planted_file_takes_the_first_files_package_and_errs_on_its_line() {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("A.java");
        std::fs::write(&first, "// header\npackage a.b;\nclass A {}\n").unwrap();
        let planted = plant(&first).unwrap();
        let text = std::fs::read_to_string(planted).unwrap();
        assert!(text.starts_with("package a.b;\n"));
        assert_eq!(
            text.lines().nth(PLANTED_LINE as usize),
            Some("    int value = \"text\";")
        );
    }
}
