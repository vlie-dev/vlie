// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The catalog's groups C to Q, run in one session after its milestones
//! (ADR-0488). Groups A and B are the milestones and the startup sessions;
//! group N is the resource sampler, whose processor time per group is
//! recorded here (REQ-3969).

mod completion;
pub mod edits;
pub mod requests;
pub mod stress;

pub(crate) use stress::{before_indexed, unwatched_discovery};

use std::time::Instant;

use super::Plan;
use super::catalog::{CATALOG, Spec};
use super::session::Session;
use vlie_bench_harness::outcome::Outcome;
use vlie_bench_harness::record::Unit;

/// The catalog's groups this module runs, in catalog order: every group but
/// A and B, the milestones and startup sessions, and N, the sampler's.
pub fn groups() -> Vec<char> {
    let mut groups: Vec<char> = CATALOG
        .iter()
        .map(Spec::group)
        .filter(|g| !matches!(g, 'A' | 'B' | 'N'))
        .collect();
    groups.dedup();
    groups
}

/// The scenarios that run in a session of their own, after the main one:
/// M3 before the server indexes, Q5 with no watched-file registration.
const OWN_SESSION: [&str; 2] = ["M3", "Q5"];

/// The scenarios of `group` that still need a `no site` row: those of the
/// catalog with no result in the session, as `recorded` tells, and no session
/// of their own.
pub fn unrecorded(group: char, recorded: impl Fn(&str) -> bool) -> Vec<&'static Spec> {
    CATALOG
        .iter()
        .filter(|s| s.group() == group && !OWN_SESSION.contains(&s.id) && !recorded(s.id))
        .collect()
}

/// Run every group `plan` selects, recording each group's processor time.
pub(crate) fn run_all(session: &mut Session<'_>, plan: &Plan) {
    for group in groups().into_iter().filter(|g| plan.runs_group(*g)) {
        let started = Instant::now();
        run_group(group, session, plan);
        // The sampler reads every 100 ms, so the group's last reading is at
        // most that far behind its end.
        std::thread::sleep(std::time::Duration::from_millis(150));
        if let Some(cpu) = session.cpu_between(started, Instant::now()) {
            session.record_once_in(
                "N2",
                &format!("processor time, group {group}"),
                Unit::Seconds,
                cpu,
            );
        }
    }
}

/// Execute a catalog group against an established session, recording an
/// explicit no-site outcome for any scenario without a measured site.
pub fn run_group(group: char, session: &mut Session<'_>, plan: &Plan) {
    match group {
        'C' | 'D' => edits::run(group, session, plan),
        'E' | 'F' => completion::run(group, session, plan),
        'G'..='L' => requests::run(group, session, plan),
        _ => stress::run(group, session, plan),
    }
    for spec in unrecorded(group, |id| session.has_result(id)) {
        session.record(spec, spec.title, 1, (Outcome::NoSite, None));
    }
}
