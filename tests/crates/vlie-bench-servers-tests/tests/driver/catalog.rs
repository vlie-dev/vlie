// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use vlie_bench_servers::servers::catalog::{CATALOG, Spec, find};
use vlie_bench_servers::servers::record::Kind;

use crate::registration::REGISTRATIONS;

/// The identifiers SPC-0831's catalog table lists, read from the
/// specification itself.
fn specified() -> BTreeSet<String> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../project/specs/SPC-0831-server-comparison.md"
    );
    let text = std::fs::read_to_string(path).unwrap();
    let table = text
        .split("### Scenarios")
        .nth(1)
        .unwrap()
        .split("### Resources")
        .next()
        .unwrap();
    let mut ids = BTreeSet::new();
    for line in table
        .lines()
        .filter(|l| l.starts_with("| ") && !l.starts_with("| Group"))
    {
        for word in line.split(|c: char| !c.is_ascii_alphanumeric()) {
            let mut chars = word.chars();
            let is_id = chars.next().is_some_and(|c| ('A'..='Q').contains(&c))
                && word.len() <= 3
                && chars.clone().count() > 0
                && chars.all(|c| c.is_ascii_digit());
            if is_id {
                ids.insert(word.to_string());
            }
        }
    }
    ids
}

#[test]
fn the_catalog_matches_the_specification() {
    let catalog: BTreeSet<String> = CATALOG.iter().map(|s| s.id.to_string()).collect();
    let specified = specified();
    let missing: Vec<_> = specified.difference(&catalog).collect();
    let extra: Vec<_> = catalog.difference(&specified).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "in SPC-0831 only: {missing:?}; in the catalog only: {extra:?}"
    );
    assert_eq!(CATALOG.len(), catalog.len(), "an identifier repeats");
}

#[test]
fn the_catalog_has_every_group_a_to_q_in_order() {
    let groups: Vec<char> = CATALOG.iter().map(Spec::group).collect();
    let mut sorted = groups.clone();
    sorted.sort();
    assert_eq!(groups, sorted);
    let distinct: BTreeSet<char> = groups.into_iter().collect();
    assert_eq!(distinct, ('A'..='Q').collect());
}

/// Within a group the numbers count up from 1, so a report lists `E2`
/// before `E10`.
#[test]
fn each_group_is_numbered_from_one_without_a_gap() {
    let mut last = (' ', 0);
    for spec in CATALOG {
        let number: u32 = spec.id[1..].parse().unwrap();
        let expected = if spec.group() == last.0 {
            last.1 + 1
        } else {
            1
        };
        assert_eq!(number, expected, "{}", spec.id);
        last = (spec.group(), number);
    }
}

#[test]
fn a_scenario_is_found_by_its_exact_identifier() {
    for (id, found) in [
        ("A1", true),
        ("E10", true),
        ("Q5", true),
        ("E1", true),
        ("E18", false),
        ("e1", false),
        ("R1", false),
        ("A", false),
        ("", false),
    ] {
        assert_eq!(find(id).map(|s| s.id), found.then_some(id), "{id:?}");
    }
}

/// REQ-3931: every figure names the event that starts its clock and the
/// one that stops it.
#[test]
fn every_scenario_names_its_title_and_both_events() {
    for spec in CATALOG {
        for (what, text) in [
            ("title", spec.title),
            ("start", spec.start),
            ("stop", spec.stop),
        ] {
            assert!(!text.trim().is_empty(), "{} has no {what}", spec.id);
        }
    }
}

/// REQ-3932: a list, such as document symbols, workspace symbols,
/// references or semantic tokens, is timed to its last byte too, and a
/// single value to its first.
#[test]
fn a_list_result_is_timed_to_its_last_byte() {
    for (id, stop) in [
        ("G6", "response last byte"),
        ("H1", "response last byte"),
        ("H2", "response last byte"),
        ("H3", "response last byte"),
        ("H6", "response last byte"),
        ("K1", "response last byte"),
        ("K5", "response last byte"),
        ("K6", "response last byte"),
        ("D5", "response last byte"),
        ("F3", "response first byte"),
        ("G1", "response first byte"),
        ("K7", "response first byte"),
    ] {
        assert_eq!(find(id).unwrap().stop, stop, "{id}");
    }
}

/// REQ-3933, REQ-3950: a milestone is timed once a run from spawn.
#[test]
fn milestones_and_resources_are_per_run_figures_and_requests_are_pooled() {
    for id in ["B1", "B2", "B3", "B4", "B5", "B6"] {
        let spec = find(id).unwrap();
        assert_eq!(
            (spec.start, spec.kind),
            ("process spawn", Kind::PerRun),
            "{id}"
        );
    }
    for spec in CATALOG {
        let kind = match spec.group() {
            'A' | 'B' | 'N' => Some(Kind::PerRun),
            'D' | 'E' | 'F' | 'G' | 'H' | 'I' | 'J' | 'K' | 'L' | 'O' | 'P' => {
                Some(Kind::PerRequest)
            }
            _ => None,
        };
        if let Some(kind) = kind {
            assert_eq!(spec.kind, kind, "{}", spec.id);
        }
    }
    for (id, kind) in [
        ("C1", Kind::PerRequest),
        ("C10", Kind::PerRun),
        ("M4", Kind::PerRequest),
        ("Q1", Kind::PerRequest),
        ("Q4", Kind::PerRun),
    ] {
        assert_eq!(find(id).unwrap().kind, kind, "{id}");
    }
}

/// REQ-3945: a server can offer every capability the catalog gates a
/// scenario on by registering its request, and startup scenarios are gated
/// on none.
#[test]
fn every_gating_capability_can_be_registered() {
    for spec in CATALOG {
        if let Some(capability) = spec.capability {
            assert!(
                REGISTRATIONS.iter().any(|(c, _)| *c == capability),
                "{}: {capability}",
                spec.id
            );
        }
        if matches!(spec.group(), 'A' | 'B' | 'N' | 'P') {
            assert_eq!(spec.capability, None, "{}", spec.id);
        }
    }
}
