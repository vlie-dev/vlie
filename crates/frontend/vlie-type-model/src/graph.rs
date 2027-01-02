// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Graph traversal and the dependency order of mutually dependent types.

use std::collections::VecDeque;
use std::hash::Hash;
use std::sync::Arc;

use rustc_hash::FxHashMap;

/// The strongly connected component of each node of the graph whose edges
/// `depends` lists per node, as a component number per node (iterative Tarjan's
/// algorithm so deep variable chains cannot overflow the stack). Two nodes
/// share a number exactly when each reaches the other, and a component that
/// another one leads to has the smaller number. An edge to a number that is
/// no node is ignored.
///
/// Takes time and memory proportional to the nodes and edges.
pub fn strongly_connected_components(depends: &[Vec<usize>]) -> Vec<usize> {
    let n = depends.len();
    let mut index: Vec<Option<usize>> = vec![None; n];
    let mut low = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut tarjan_stack = Vec::new();
    let mut next_index = 0usize;
    let mut component = vec![0usize; n];
    let mut next_component = 0usize;
    let mut call_stack: Vec<(usize, usize)> = Vec::new();

    for start in 0..n {
        if index[start].is_some() {
            continue;
        }
        index[start] = Some(next_index);
        low[start] = next_index;
        next_index += 1;
        tarjan_stack.push(start);
        on_stack[start] = true;
        call_stack.push((start, 0));

        while let Some((v, next_edge)) = call_stack.last_mut() {
            let v = *v;
            if let Some(&w) = depends[v].get(*next_edge) {
                *next_edge += 1;
                if w >= n {
                    continue;
                }
                match index[w] {
                    None => {
                        index[w] = Some(next_index);
                        low[w] = next_index;
                        next_index += 1;
                        tarjan_stack.push(w);
                        on_stack[w] = true;
                        call_stack.push((w, 0));
                    }
                    Some(w_idx) if on_stack[w] => {
                        low[v] = low[v].min(w_idx);
                    }
                    Some(_) => {}
                }
            } else {
                if Some(low[v]) == index[v] {
                    while let Some(w) = tarjan_stack.pop() {
                        on_stack[w] = false;
                        component[w] = next_component;
                        if w == v {
                            break;
                        }
                    }
                    next_component += 1;
                }
                let finished_low = low[v];
                call_stack.pop();
                if let Some(&(parent, _)) = call_stack.last() {
                    low[parent] = low[parent].min(finished_low);
                }
            }
        }
    }
    component
}

/// Nodes reached by a breadth-first walk, with the shortest distance to each
/// one and their order of discovery. The root has distance zero.
pub struct BreadthFirst<N> {
    /// A distance for every discovered node.
    pub distances: FxHashMap<N, u32>,
    /// Each discovered node once, in breadth-first order.
    pub ordered: Vec<(N, u32)>,
}

/// Walk the graph starting at `root`. Each reachable node's adjacency row
/// is read once, each edge once, and ties follow the input adjacency order.
pub fn breadth_first<'a, N, Edges>(
    root: &'a N,
    mut edges: impl FnMut(&N) -> Edges,
) -> BreadthFirst<N>
where
    N: Clone + Eq + Hash + 'a,
    Edges: IntoIterator<Item = &'a N>,
{
    let mut distances = FxHashMap::default();
    let mut ordered = Vec::new();
    let mut queue = VecDeque::new();
    distances.insert(root.clone(), 0);
    queue.push_back((root, 0u32));
    while let Some((node, depth)) = queue.pop_front() {
        ordered.push((node.clone(), depth));
        for next in edges(node) {
            if !distances.contains_key(next) {
                distances.insert(next.clone(), depth + 1);
                queue.push_back((next, depth + 1));
            }
        }
    }
    BreadthFirst { distances, ordered }
}

/// Index the sibling parameters named in each parameter's direct bounds.
/// Each parameter name and each direct bound name is read once. The first
/// declaration of a duplicate name wins, and names outside the parameter
/// list or beyond the representable index range are ignored.
pub fn parameter_bound_indices<'a, P, Bounds>(
    parameters: &'a [P],
    mut name: impl FnMut(&'a P) -> &'a str,
    mut bounds: impl FnMut(&'a P) -> Bounds,
) -> Box<[Arc<[u16]>]>
where
    Bounds: IntoIterator<Item = &'a str>,
{
    let mut by_name = FxHashMap::with_capacity_and_hasher(parameters.len(), Default::default());
    for (position, parameter) in parameters.iter().enumerate() {
        if let Ok(index) = u16::try_from(position) {
            by_name.entry(name(parameter)).or_insert(index);
        }
    }
    parameters
        .iter()
        .map(|parameter| {
            bounds(parameter)
                .into_iter()
                .filter_map(|bound| by_name.get(bound).copied())
                .collect::<Arc<[u16]>>()
        })
        .collect()
}
