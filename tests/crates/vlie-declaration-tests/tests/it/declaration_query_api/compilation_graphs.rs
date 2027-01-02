// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Visibility over any graph of compilations, cyclic and diamond ones
//! included.

use std::collections::{BTreeMap, VecDeque};

use proptest::prelude::*;
use salsa::Setter as _;
use vlie_declaration_index::{
    ClassViewKey, ScopedTypeIndex, resolve_type_id_from, resolve_type_id_in_view,
};
use vlie_salsa::{Compilation, FileCompilations, FileId, TestDb};

use super::{cancel_at_each_query, compile, depending, id, shown, shown_all};

const NAMES: [&str; 5] = ["a", "b", "c", "d", "e"];

/// One file with a class `p.C` for each compilation.
fn graph(fixture: &mut TestDb, edges: &[Vec<usize>]) -> FileCompilations {
    let files: Vec<(FileId, &str)> = edges
        .iter()
        .zip(NAMES)
        .map(|(_, name)| (fixture.add_java("package p; public class C {}").1, name))
        .collect();
    fixture.seal_workspace();
    let table = compile(fixture, &files, []);
    table
        .set_compilations(fixture.db_mut())
        .to(compilations(edges));
    table
}

fn compilations(edges: &[Vec<usize>]) -> BTreeMap<vlie_salsa::CompilationId, Compilation> {
    edges
        .iter()
        .zip(NAMES)
        .map(|(edges, name)| {
            let names: Vec<&str> = edges.iter().map(|&to| NAMES[to]).collect();
            (id(name), depending(&names))
        })
        .collect()
}

fn seen(fixture: &TestDb, from: usize) -> Vec<String> {
    let db = fixture.db();
    let scoped = ScopedTypeIndex::new(db, FileId::new(from as u32));
    shown_all(db, scoped.lookup("p", "C"))
}

/// The distance of every compilation from `from`, along the edges.
fn distances(edges: &[Vec<usize>], from: usize) -> BTreeMap<usize, usize> {
    let mut found = BTreeMap::from([(from, 0)]);
    let mut queue = VecDeque::from([from]);
    while let Some(at) = queue.pop_front() {
        for &to in &edges[at] {
            if !found.contains_key(&to) {
                found.insert(to, found[&at] + 1);
                queue.push_back(to);
            }
        }
    }
    found
}

/// The declarations by distance, those of one distance in the workspace's
/// order.
fn expected(edges: &[Vec<usize>], from: usize) -> Vec<String> {
    let mut ranked: Vec<(usize, usize)> = distances(edges, from)
        .into_iter()
        .map(|(compilation, distance)| (distance, compilation))
        .collect();
    ranked.sort_unstable();
    ranked.iter().map(|(_, at)| format!("{at}:p.C")).collect()
}

/// Graphs worked out by hand: a diamond, a cycle, a self-edge and a repeated
/// one.
#[test]
fn a_compilation_sees_its_closure_nearest_first() {
    for (edges, from, seen_classes) in [
        // a reads b and c, which both read d.
        (
            vec![vec![1, 2], vec![3], vec![3], vec![]],
            0,
            &["0:p.C", "1:p.C", "2:p.C", "3:p.C"][..],
        ),
        (
            vec![vec![1, 2], vec![3], vec![3], vec![]],
            1,
            &["1:p.C", "3:p.C"],
        ),
        // The long way round to d doesn't put it behind c.
        (
            vec![vec![1, 3], vec![2], vec![3], vec![]],
            0,
            &["0:p.C", "1:p.C", "3:p.C", "2:p.C"],
        ),
        (
            vec![vec![1], vec![2], vec![0]],
            1,
            &["1:p.C", "2:p.C", "0:p.C"],
        ),
        (vec![vec![0, 1, 1], vec![]], 0, &["0:p.C", "1:p.C"]),
        (vec![vec![], vec![0]], 0, &["0:p.C"]),
    ] {
        let mut fixture = TestDb::new();
        graph(&mut fixture, &edges);
        assert_eq!(seen(&fixture, from), seen_classes, "{edges:?} from {from}");
        assert_eq!(expected(&edges, from), seen_classes, "the model disagrees");
    }
}

fn edges() -> impl Strategy<Value = Vec<Vec<usize>>> {
    prop::collection::vec(prop::collection::vec(0..NAMES.len(), 0..4), NAMES.len())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    /// A breadth-first search of the graph gives what every file sees, and
    /// the best of it is what a lookup by file and by view finds. A table
    /// changed in place gives the same.
    #[test]
    fn a_lookup_follows_any_graph(before in edges(), after in edges()) {
        let mut fixture = TestDb::new();
        let table = graph(&mut fixture, &before);
        for edges in [&before, &after] {
            table.set_compilations(fixture.db_mut()).to(compilations(edges));
            for from in 0..NAMES.len() {
                let all = expected(edges, from);
                prop_assert_eq!(&seen(&fixture, from), &all);
                let db = fixture.db();
                let file = FileId::new(from as u32);
                let best = resolve_type_id_from(db, file, "p", "C").unwrap();
                prop_assert_eq!(&shown(db, best), &all[0]);
                let view = ClassViewKey::of_file(db, file);
                prop_assert_eq!(resolve_type_id_in_view(db, view, "p", "C"), Some(best));
            }
        }
    }
}

/// A lookup over a cyclic graph that is stopped anywhere gives the whole
/// answer when it is made again.
#[test]
fn a_cancelled_lookup_over_a_cycle_is_made_again() {
    let edges = vec![vec![1], vec![2, 3], vec![0], vec![]];
    let queries = cancel_at_each_query(
        |fixture| {
            graph(fixture, &edges);
        },
        |db| {
            (0..4)
                .map(|from| {
                    let scoped = ScopedTypeIndex::new(db, FileId::new(from));
                    shown_all(db, scoped.lookup("p", "C"))
                })
                .collect::<Vec<_>>()
        },
    );
    assert!(queries > 4, "{queries}");
}
