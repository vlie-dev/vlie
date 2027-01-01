// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The catalog's groups C to Q, run in one session after its milestones
//! (ADR-0488). Groups A and B are the milestones and the startup sessions;
//! group N is the resource sampler, whose processor time per group is
//! recorded here (REQ-3969).

pub mod completion;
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
fn groups() -> Vec<char> {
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

/// Run every group `plan` selects, recording each group's processor time.
pub(crate) fn run_all(session: &mut Session<'_>, plan: &Plan) {
    for group in groups().into_iter().filter(|g| plan.runs_group(*g)) {
        let started = Instant::now();
        match group {
            'C' | 'D' => edits::run(group, session, plan),
            'E' | 'F' => completion::run(group, session, plan),
            'G'..='L' => requests::run(group, session, plan),
            _ => stress::run(group, session, plan),
        }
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
        // A scenario that found no position of its kind in the project sent
        // nothing and recorded nothing; it still gets its row (ADR-0488).
        // M3 and Q5 record in sessions of their own, after this one, so
        // this session can't know whether they found a site.
        for spec in CATALOG
            .iter()
            .filter(|s| s.group() == group && !OWN_SESSION.contains(&s.id))
        {
            if !session.has_result(spec.id) {
                session.record(spec, spec.title, 1, (Outcome::NoSite, None));
            }
        }
    }
}
