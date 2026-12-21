// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The six startup milestones of the first opened file, timed from spawn
//! (REQ-3933), each reached only when its notifications have arrived and a
//! probe has passed its check (REQ-3934). Groups A and B of the catalog.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::judge::{failure, satisfies};
use super::outcome::Outcome;
use super::session::{Session, milestone_timeout, seconds};
use crate::facts::check;
use crate::facts::positions::{Category, Expected, Site};
use crate::servers::Milestone;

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
    let Ok(uri) = session.open(&first.file) else {
        session.record_once_failed("B2", "first syntax answer", Outcome::Error);
        return;
    };
    let (spawned, initialized) = (session.spawned, session.initialized);
    // B2 and A2: the first passing syntax answer.
    let mut missing = Vec::new();
    let syntax = poll(session, |s| {
        let response = s.request(
            "textDocument/documentSymbol",
            json!({"textDocument": {"uri": uri}}),
        );
        passing(response, |a| {
            if let Expected::Symbols(names) = &first.expected {
                missing = check::missing_symbols(a, names);
            }
            satisfies("textDocument/documentSymbol", &first.expected, a)
        })
    });
    if syntax.is_err() && !missing.is_empty() {
        // Name what the last answer lacked, so a wrong expectation in the
        // facts can be told from a server that never answers fully.
        eprintln!(
            "  {}: document symbols never held {} expected names, such as {:?}",
            session.desc.id,
            missing.len(),
            &missing[..missing.len().min(10)]
        );
    }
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
        None => session.record_once_failed("B3", "first semantic answer", Outcome::NotOffered),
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

/// Send `probe` every [`POLL`] until it returns the instant of a passing
/// answer, an outcome that ends the wait, or the milestone times out.
fn poll(
    session: &mut Session<'_>,
    mut probe: impl FnMut(&mut Session<'_>) -> Result<Option<Instant>, Outcome>,
) -> Result<Instant, Outcome> {
    let deadline = Instant::now() + milestone_timeout();
    loop {
        match probe(session) {
            Ok(Some(at)) => return Ok(at),
            Err(Outcome::Crashed) => return Err(Outcome::Crashed),
            Ok(None) | Err(_) if Instant::now() > deadline => return Err(Outcome::Timeout),
            _ => std::thread::sleep(POLL),
        }
    }
}

/// The first-byte instant of `response` when its answer passes `check`.
fn passing(
    response: anyhow::Result<crate::lsp_client::Response>,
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
    let Ok(uri) = session.open(&site.file) else {
        return Err(Outcome::Error);
    };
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
    let Ok(uri) = session.open(planted) else {
        return Err(Outcome::Error);
    };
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
/// another file passes.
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
        let (found, methods) = {
            let seen = session.client.notifications();
            let found: Vec<Option<Instant>> = matchers
                .iter()
                .map(|m| seen.iter().find(|n| m.matches(&n.value)).map(|n| n.first))
                .collect();
            let methods: std::collections::BTreeSet<String> = seen
                .iter()
                .filter_map(|n| n.value["method"].as_str().map(str::to_string))
                .collect();
            (found, methods)
        };
        if found.iter().all(Option::is_some) {
            signalled = found.into_iter().flatten().max().unwrap_or(signalled);
            break;
        }
        if session.client.exited() {
            return Err(Outcome::Crashed);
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
            eprintln!(
                "  {}: {milestone:?} never signalled; missing {unmet:?}; received {methods:?}",
                session.desc.id
            );
            return Err(Outcome::Timeout);
        }
        std::thread::sleep(POLL);
    }
    let Some(target) = session
        .facts
        .positions(Category::TopLevelType, 1)
        .into_iter()
        .next()
    else {
        return Ok(signalled);
    };
    let query = match &target.expected {
        Expected::Target(t) => t.name.clone(),
        _ => return Ok(signalled),
    };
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
        Ok(at) => eprintln!(
            "  {} {id} {figure}: {:.2} s",
            session.desc.id,
            seconds(*at, spawned)
        ),
        Err(outcome) => eprintln!("  {} {id} {figure}: {}", session.desc.id, outcome.name()),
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
                    crate::bench::record::Unit::Bytes,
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
