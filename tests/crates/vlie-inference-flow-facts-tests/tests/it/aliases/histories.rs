// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The relation against the values that variables really hold, over
//! generated programs.
//!
//! A value is the object some write made, or a property of a value. The
//! properties of these programs never change, so the places of two equal
//! values stay equal until a variable is written.

use vlie_inference_flow_facts::InferenceFlow;
use vlie_salsa::TestDb;

use super::{assign, place, relation, run, text};
use crate::support::flow;

const VARIABLES: [&str; 5] = ["a", "b", "c", "d", "e"];
const PATHS: [&str; 6] = ["", ".x", ".y", ".x.x", ".x.y", ".y.x"];

/// A small repeatable generator (xorshift).
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 >> 33).unwrap() % limit
    }

    fn variable(&mut self) -> &'static str {
        VARIABLES[self.below(VARIABLES.len())]
    }

    /// A step of a program: a write, a write by a closure, or a copy.
    fn step(&mut self) -> String {
        let target = self.variable();
        match self.below(6) {
            0 | 1 => format!("!{target}"),
            2 => format!("~{target}"),
            _ => format!("{target}={}{}", self.variable(), PATHS[self.below(3)]),
        }
    }
}

/// The value of each variable on one path: the write that made the object
/// it came from, and the properties read from there.
#[derive(Clone)]
struct World {
    values: Vec<String>,
    writes: usize,
}

impl World {
    fn new() -> Self {
        let values = VARIABLES.iter().map(|name| format!("initial {name}"));
        Self {
            values: values.collect(),
            writes: 0,
        }
    }

    fn variable(name: &str) -> usize {
        VARIABLES.iter().position(|known| *known == name).unwrap()
    }

    fn value(&self, place: &str) -> String {
        let (variable, path) = place.split_at(1);
        format!("{}{path}", self.values[Self::variable(variable)])
    }

    fn run(&mut self, step: &str) {
        if let Some((target, source)) = step.split_once('=') {
            self.values[Self::variable(target)] = self.value(source);
        } else {
            self.writes += 1;
            self.values[Self::variable(&step[1..])] = format!("write {}", self.writes);
        }
    }
}

/// Every pair of places up to two properties deep.
fn place_pairs() -> Vec<(String, String)> {
    let places: Vec<_> = VARIABLES
        .iter()
        .flat_map(|variable| PATHS.iter().map(move |path| format!("{variable}{path}")))
        .collect();
    let pairs = |(index, first): (usize, &String)| {
        let first = first.clone();
        places[..index]
            .iter()
            .map(move |second| (first.clone(), second.clone()))
            .collect::<Vec<_>>()
    };
    places.iter().enumerate().flat_map(pairs).collect()
}

/// Whether a closure may write `step`'s variable here. A copy keeps the
/// closure from changing what its source is known to be; another variable
/// needs the capture stability of its reads, which is no part of a relation.
fn applies(flow: &InferenceFlow<'_>, step: &str) -> bool {
    match step.split_once('=') {
        // `a = a.x` keeps no name for the old value of `a`.
        Some((target, source)) => !place(source).is_within(&place(target)),
        None => !step.starts_with('~') || flow.is_alias(&place(&step[1..])),
    }
}

/// Run up to `steps` generated steps, in the flow and in every world.
fn run_steps(
    random: &mut Random,
    steps: usize,
    flow: &mut InferenceFlow<'_>,
    worlds: &mut [World],
    history: &mut String,
) {
    for _ in 0..steps {
        let step = random.step();
        if !applies(flow, &step) {
            continue;
        }
        run(flow, &step);
        for world in &mut *worlds {
            world.run(&step);
        }
        history.push_str(&step);
        history.push(' ');
    }
}

#[test]
fn straight_line_code_knows_exactly_the_places_with_equal_values() {
    let db = TestDb::default();
    let pairs = place_pairs();
    for seed in 1..=120 {
        let mut random = Random(seed * 0x9E37_79B9);
        let mut flow = flow(db.db());
        let mut world = [World::new()];
        let mut history = String::new();
        run_steps(&mut random, 12, &mut flow, &mut world, &mut history);
        for (first, second) in &pairs {
            assert_eq!(
                flow.representative(&place(first)) == flow.representative(&place(second)),
                world[0].value(first) == world[0].value(second),
                "{first} and {second} after {history}: {}",
                relation(&flow)
            );
        }
    }
}

#[test]
fn a_place_shares_its_representative_only_with_equal_values_on_every_path() {
    let db = TestDb::default();
    let pairs = place_pairs();
    let mut joined_copies = 0;
    for seed in 1..=120 {
        let mut random = Random(seed * 0x9E37_79B9);
        let mut flow = flow(db.db());
        let mut left = vec![World::new()];
        let mut history = String::new();
        for _ in 0..3 {
            run_steps(&mut random, 4, &mut flow, &mut left, &mut history);
            let mut right = left.clone();
            let arm = random.below(3);
            flow.defer_continuation();
            history.push_str("[ ");
            run_steps(&mut random, arm, &mut flow, &mut left, &mut history);
            let left_exit = flow.freeze_point();
            flow.follow_continuation();
            history.push_str("| ");
            let arm = random.below(3);
            run_steps(&mut random, arm, &mut flow, &mut right, &mut history);
            let right_exit = flow.freeze_point();
            history.push_str("] ");
            let node = flow.join_nodes(left_exit, right_exit);
            flow.follow_point(node);
            left.append(&mut right);
            joined_copies += flow.value_aliases().len();
            for (first, second) in &pairs {
                let known =
                    flow.representative(&place(first)) == flow.representative(&place(second));
                let equal = left
                    .iter()
                    .all(|world| world.value(first) == world.value(second));
                assert!(
                    !known || equal,
                    "{first} and {second} after {history}: {}",
                    relation(&flow)
                );
            }
        }
    }
    assert!(
        joined_copies > 100,
        "the joins keep copies: {joined_copies}"
    );
}

#[test]
fn no_representative_is_read_through_a_copy() {
    let db = TestDb::default();
    for seed in 1..=200 {
        let mut random = Random(seed * 0x9E37_79B9);
        let mut flow = flow(db.db());
        for _ in 0..30 {
            let source = place(&format!(
                "{}{}",
                random.variable(),
                PATHS[random.below(PATHS.len())]
            ));
            let target = place(random.variable());
            assign(&mut flow, &target, &source);
            for (copy, representative) in &flow.value_aliases() {
                assert_eq!(copy.path_len(), 0, "{}", relation(&flow));
                assert!(!flow.is_alias(representative), "{}", relation(&flow));
                assert_eq!(
                    text(&flow.representative(representative)),
                    text(representative)
                );
            }
        }
    }
}
