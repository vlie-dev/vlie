// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Group O: a long typing session, its latency and resident memory per
//! window of edits (REQ-3964).

use std::time::{Duration, Instant};

use crate::bench::record::Unit;
use crate::bench::servers::catalog::Spec;
use crate::bench::servers::judge::{self, failure};
use crate::bench::servers::outcome::Outcome;
use crate::bench::servers::session::{REQUEST_TIMEOUT, Session};
use crate::facts::check;
use crate::facts::positions::{Category, Expected, Site};
#[cfg(test)]
use crate::facts::schema::Pos;

use super::{Doc, InFlight, ONCE, at_position, offered};

use crate::bench::soak::{COMPLETION_EVERY, EDITS, PACE, WINDOW, space_edit, within_memory_budget};

pub(super) fn run(session: &mut Session<'_>) {
    let Some(spec) = offered(session, "O1") else {
        return;
    };
    let Some((site, label)) = soak_site(session) else {
        return;
    };
    let mut doc = match Doc::open(session, &site.file) {
        Ok(doc) => doc,
        Err(e) => return session.record(spec, &window_figure(0), ONCE, (failure(&e), None)),
    };
    let window_ends = type_for_a_working_day(session, spec, &mut doc, &site, &label);
    let _ = doc.restore(session);
    // The sampler reads every 100 ms; wait for the reading after the last
    // window's end.
    std::thread::sleep(Duration::from_millis(150));
    let mut resident = Vec::new();
    for (window, at) in window_ends {
        if let Some(bytes) = session.resident_at(at) {
            let figure = format!("resident memory, {}", window_figure(window));
            session.record_once_in("O1", &figure, Unit::Bytes, bytes as f64);
            resident.push((window, bytes));
        }
    }
    if let Some(outcome) = flat_memory_outcome(&resident) {
        session.record(spec, FLAT_MEMORY_FIGURE, ONCE, (outcome, None));
    }
}

/// The figure REQ-4014 is judged under.
const FLAT_MEMORY_FIGURE: &str = "resident memory, last window within 10% of the first";

/// REQ-4014's verdict on the resident memory read at each window's end:
/// passed when the last window's stays within 10% of the first window's.
/// `None` when the session read neither the first nor the last window, so
/// there is nothing to judge.
fn flat_memory_outcome(resident: &[(usize, u64)]) -> Option<Outcome> {
    let last_window = window_of(EDITS - 1);
    let first = resident.iter().find(|(w, _)| *w == 0)?.1;
    let last = resident.iter().find(|(w, _)| *w == last_window)?.1;
    let flat = within_memory_budget(first, last);
    Some(if flat {
        Outcome::Passed
    } else {
        Outcome::Failed
    })
}

/// The first member-select site, where every completion is asked.
fn soak_site(session: &Session<'_>) -> Option<(Site, String)> {
    let site = session
        .facts
        .positions(Category::MemberSelect, 1)
        .into_iter()
        .next()?;
    match &site.expected {
        Expected::Label(label) => {
            let label = label.clone();
            Some((site, label))
        }
        _ => None,
    }
}

/// `window N`, 1-based.
fn window_figure(window: usize) -> String {
    format!("window {}", window + 1)
}

/// The 0-based window edit `n` falls in.
fn window_of(n: usize) -> usize {
    n / WINDOW
}

/// Send every edit at [`PACE`], a completion at `site` after every
/// [`COMPLETION_EVERY`]th, when the text is the original, and record each
/// completion under its window. Returns each finished window's end.
fn type_for_a_working_day(
    session: &mut Session<'_>,
    spec: &Spec,
    doc: &mut Doc,
    site: &Site,
    label: &str,
) -> Vec<(usize, Instant)> {
    let mut flight = InFlight::new(REQUEST_TIMEOUT);
    let mut window_ends = Vec::new();
    let started = Instant::now();
    for n in 0..EDITS {
        let slot = started + PACE * n as u32;
        std::thread::sleep(slot.saturating_duration_since(Instant::now()));
        let (start, end, text) = space_edit(n, site.position.0);
        if let Err(e) = doc.edit(session, start, end, text) {
            session.record(
                spec,
                &window_figure(window_of(n)),
                ONCE,
                (failure(&e), None),
            );
            break;
        }
        if (n + 1) % COMPLETION_EVERY == 0 {
            let params = at_position(&doc.uri, site.position);
            let sent = flight.send(
                &mut session.client,
                "textDocument/completion",
                params,
                window_of(n),
            );
            if let Err(e) = sent {
                session.record(
                    spec,
                    &window_figure(window_of(n)),
                    ONCE,
                    (failure(&e), None),
                );
                break;
            }
        }
        let answered = flight.harvest(&mut session.client);
        record_answers(session, spec, label, answered);
        if (n + 1) % WINDOW == 0 {
            window_ends.push((window_of(n), Instant::now()));
        }
    }
    let answered = flight.drain(&mut session.client);
    record_answers(session, spec, label, answered);
    window_ends
}

fn record_answers(
    session: &mut Session<'_>,
    spec: &Spec,
    label: &str,
    answered: Vec<(usize, anyhow::Result<crate::lsp_client::Response>)>,
) {
    for (window, answer) in answered {
        let sample = judge::judge(answer, false, |a| check::completion_has(a, label));
        session.record(spec, &window_figure(window), ONCE, sample);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Applies one edit to `text`, as the server would.
    fn apply(text: &str, (start, end, insert): (Pos, Pos, &str)) -> String {
        let mut text = text.to_string();
        let range = super::super::offset(&text, start)..super::super::offset(&text, end);
        text.replace_range(range, insert);
        text
    }

    #[test]
    fn the_space_edits_return_the_text_to_its_original_every_second_edit() {
        let original = "class A {\n    void f() { a.size(); }\n}\n";
        let mut text = original.to_string();
        for n in 0..COMPLETION_EVERY {
            text = apply(&text, space_edit(n, 1));
            assert_eq!(text == original, n % 2 == 1, "after edit {n}");
        }
        assert_eq!(text, original);
    }

    #[test]
    fn edits_fall_in_ten_windows_of_five_hundred() {
        assert_eq!(window_of(0), 0);
        assert_eq!(window_of(499), 0);
        assert_eq!(window_of(500), 1);
        assert_eq!(window_of(EDITS - 1), 9);
        assert_eq!(window_figure(window_of(EDITS - 1)), "window 10");
    }

    #[test]
    fn memory_within_ten_percent_of_the_first_window_passes_req_4014() {
        let session = |last| [(0, 1_000), (5, 2_000), (9, last)];
        assert_eq!(flat_memory_outcome(&session(1_100)), Some(Outcome::Passed));
        assert_eq!(flat_memory_outcome(&session(900)), Some(Outcome::Passed));
        assert_eq!(flat_memory_outcome(&session(1_101)), Some(Outcome::Failed));
        assert_eq!(flat_memory_outcome(&[(0, 1_000)]), None);
    }
}
