// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Readability and resolution over generated `requires` graphs, each answer
//! compared with a relation computed from JLS 7.7.1 by another algorithm.

use std::collections::BTreeSet;

use smol_str::SmolStr;
use vlie_core::JavaVersion;
use vlie_jpms::module_path::unnamed_module_resolved;
use vlie_jpms::{ModuleGraph, ModulePath, RequiresDir};

use crate::graphs::{Numbers, graph, node, options, platform};

const MODULES: usize = 12;
/// Modules a `requires` names and no descriptor declares.
const GHOSTS: usize = 2;

fn name(index: usize) -> String {
    format!("m{index}")
}

/// `requires` edges as `(from, to, transitive)`, with repeats, loops and
/// targets nothing declares.
type Edges = Vec<(usize, usize, bool)>;

fn edges(seed: u64, ghosts: usize) -> Edges {
    let mut numbers = Numbers::new(seed);
    let count = 1 + numbers.below(3 * MODULES);
    (0..count)
        .map(|_| {
            let from = numbers.below(MODULES);
            let to = numbers.below(MODULES + ghosts);
            (from, to, numbers.below(2) == 0)
        })
        .collect()
}

fn graph_of(edges: &Edges) -> ModuleGraph {
    let modules = (0..MODULES)
        .map(|from| {
            let mut module = node(&name(from), "");
            module.requires = edges
                .iter()
                .filter(|(source, ..)| *source == from)
                .map(|(_, to, transitive)| RequiresDir {
                    name: SmolStr::new(name(*to)),
                    transitive: *transitive,
                })
                .collect();
            module
        })
        .collect();
    graph(modules, Vec::new())
}

/// The modules each module reads, by repeated squaring of the transitive
/// edges followed by one direct edge.
fn read_by(edges: &Edges) -> Vec<BTreeSet<usize>> {
    let total = MODULES + GHOSTS;
    let mut carried = vec![vec![false; total]; total];
    for (index, row) in carried.iter_mut().enumerate() {
        row[index] = true;
    }
    for &(from, to, transitive) in edges {
        carried[from][to] |= transitive;
    }
    for via in 0..total {
        for from in 0..total {
            for to in 0..total {
                carried[from][to] |= carried[from][via] && carried[via][to];
            }
        }
    }
    (0..MODULES)
        .map(|from| {
            let direct = edges.iter().filter(|(source, ..)| *source == from);
            direct
                .flat_map(|&(_, to, _)| {
                    let carried = &carried;
                    (0..total).filter(move |&end| carried[to][end])
                })
                .chain([from])
                .collect()
        })
        .collect()
}

/// REQ-2804, REQ-2805: `reads` is the relation JLS 7.7.1 defines, whatever
/// cycles and repeats the graph holds.
#[test]
fn reads_is_the_closure_of_transitive_requires_past_the_first_edge() {
    for seed in 0..200 {
        let edges = edges(seed, 0);
        let graph = graph_of(&edges);
        for (from, read) in read_by(&edges).iter().enumerate() {
            assert!(graph.reads(&name(from), "java.base"), "seed {seed}");
            for to in 0..MODULES {
                assert_eq!(
                    graph.reads(&name(from), &name(to)),
                    read.contains(&to),
                    "seed {seed}: m{from} reads m{to} over {edges:?}"
                );
            }
        }
    }
}

/// REQ-9784: a required module with no descriptor makes every answer that
/// isn't a known read uncertain, which answers "reads"; a module whose reads
/// meet no such module keeps its exact answers.
#[test]
fn a_missing_descriptor_on_the_way_leaves_no_module_unread() {
    let (mut certain, mut uncertain) = (0, 0);
    for seed in 0..200 {
        let edges = edges(seed, GHOSTS);
        let graph = graph_of(&edges);
        for (from, read) in read_by(&edges).iter().enumerate() {
            let meets_ghost = read.iter().any(|&module| module >= MODULES);
            match meets_ghost {
                true => uncertain += 1,
                false => certain += 1,
            }
            for to in 0..MODULES {
                assert_eq!(
                    graph.reads(&name(from), &name(to)),
                    meets_ghost || read.contains(&to),
                    "seed {seed}: m{from} reads m{to} over {edges:?}"
                );
            }
        }
    }
    assert!(certain > 100 && uncertain > 100, "{certain}, {uncertain}");
}

/// Resolution follows every `requires`, transitive or not, and ends on a
/// cycle and at a module nothing describes.
#[test]
fn resolution_is_the_closure_of_every_requires() {
    for seed in 0..200 {
        let edges = edges(seed, GHOSTS);
        let graph = graph_of(&edges);
        for root in 0..MODULES {
            let mut expected = BTreeSet::from([root]);
            while let Some(next) = edges
                .iter()
                .find(|(from, to, _)| expected.contains(from) && !expected.contains(to))
            {
                expected.insert(next.1);
            }
            let mut expected: Vec<String> = expected.into_iter().map(name).collect();
            expected.push("java.base".to_string());
            expected.sort();
            let resolved = unnamed_module_resolved(
                &graph,
                &options(&["--add-modules", &name(root)]),
                &ModulePath::default(),
                JavaVersion::LATEST,
            );
            let mut resolved: Vec<String> = resolved.iter().map(ToString::to_string).collect();
            resolved.sort();
            assert_eq!(resolved, expected, "seed {seed}: m{root} over {edges:?}");
        }
    }
}

/// A chain as long as the largest workspaces' module counts, closed into a
/// cycle, is walked to its end and no module is entered twice.
#[test]
fn a_long_chain_is_walked_to_its_end() {
    const LENGTH: usize = 2_000;
    let chain = |transitive: bool| {
        let mark = if transitive { "+" } else { "" };
        let modules = (0..LENGTH)
            .map(|at| node(&name(at), &format!("{mark}{}", name((at + 1) % LENGTH))))
            .chain([node("outside", "")])
            .collect();
        graph(modules, Vec::new())
    };
    let last = name(LENGTH - 1);
    assert!(chain(true).reads("m0", &last));
    assert!(!chain(true).reads("m0", "outside"));
    assert!(!chain(false).reads("m0", &last));
    let resolved = unnamed_module_resolved(
        &chain(false),
        &options(&["--add-modules", "m7"]),
        &ModulePath::default(),
        JavaVersion::LATEST,
    );
    assert_eq!(resolved.len(), LENGTH + 1, "the chain and java.base");
}

/// A module a wide descriptor requires many times over is read once from
/// each side, and a thousand plain requires carry nothing further.
#[test]
fn a_wide_descriptor_reads_each_of_its_requires() {
    const WIDTH: usize = 1_000;
    let all: Vec<String> = (0..WIDTH).map(name).collect();
    let mut modules = vec![node("hub", &format!("{0} {0}", all.join(" ")))];
    modules.extend(all.iter().map(|leaf| node(leaf, &format!("deep {leaf}"))));
    modules.push(node("deep", ""));
    let graph = graph(modules, Vec::new());
    assert!(graph.reads("hub", "m0"));
    assert!(graph.reads("hub", "m999"));
    assert!(graph.reads("m999", "deep"));
    assert!(!graph.reads("hub", "deep"));
    assert!(!graph.reads("m0", "m1"));
}

/// A module is described by its workspace descriptor before the JDK's, and
/// one neither describes has no `requires`.
#[test]
fn a_workspace_descriptor_comes_before_the_jdks() {
    let graph = graph(
        vec![node("java.xml", "own")],
        vec![
            platform("java.xml", "java.base", Some(&[])),
            platform("java.sql", "+java.xml", Some(&[])),
        ],
    );
    let requires = |name: &str| -> Option<Vec<(String, bool)>> {
        let requires = graph.requires_of(name)?;
        Some(
            requires
                .iter()
                .map(|r| (r.name.to_string(), r.transitive))
                .collect(),
        )
    };
    assert_eq!(requires("java.xml"), Some(vec![("own".to_string(), false)]));
    assert_eq!(
        requires("java.sql"),
        Some(vec![("java.xml".to_string(), true)])
    );
    assert_eq!(requires("absent"), None);
    assert!(
        graph.reads("absent", "java.sql"),
        "no descriptor says it doesn't"
    );
    assert!(graph.reads("java.sql", "absent"));
}
