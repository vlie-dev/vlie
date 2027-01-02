// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The dependency order of type parameters and inference variables that name
//! each other in their bounds.

#[cfg(feature = "test-utils")]
thread_local! {
    /// How often [`strongly_connected_components`] entered a node, followed an
    /// edge or left a node on this thread.
    pub static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The strongly connected component of each node of the graph whose edges
/// `depends` lists per node, as a component number per node (iterative Tarjan's
/// algorithm so deep variable chains cannot overflow the stack). Two nodes
/// share a number exactly when each reaches the other, and a component that
/// another one leads to has the smaller number.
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
            #[cfg(feature = "test-utils")]
            STEPS.with(|steps| steps.set(steps.get() + 1));
            let v = *v;
            if *next_edge < depends[v].len() {
                let w = depends[v][*next_edge];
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

/// Mark vertices whose outgoing edges must be removed to break cycles,
/// considering vertices in input order. Removing a vertex's outgoing
/// edges can break cycles of vertices considered later.
/// This is the order Kotlin uses to clear cyclic type-parameter bounds.
///
/// # Panics
/// Every edge must name an existing vertex of the input graph.
pub fn break_cycles_in_order(bounds: Vec<Vec<usize>>) -> Vec<bool> {
    let mut unbounded = vec![false; bounds.len()];
    let mut pending = vec![((0..bounds.len()).collect::<Vec<_>>(), bounds)];
    while let Some((original, edges)) = pending.pop() {
        // Clearing edges cannot create a cycle in another component.
        // Revisit only the component affected by a removal.
        let components = strongly_connected_components(&edges);
        let mut members = vec![Vec::new(); edges.len()];
        for (index, &component) in components.iter().enumerate() {
            members[component].push(index);
        }
        let mut positions = vec![0; edges.len()];
        for group in members {
            let Some((&first, rest)) = group.split_first() else {
                continue;
            };
            if rest.is_empty() && !edges[first].contains(&first) {
                continue;
            }
            // Members retain declaration order. Clear the first vertex
            // before considering any remaining cycles of this component.
            unbounded[original[first]] = true;
            if rest.is_empty() {
                continue;
            }
            for (position, &member) in rest.iter().enumerate() {
                positions[member] = position;
            }
            let remaining = rest
                .iter()
                .map(|&member| {
                    edges[member]
                        .iter()
                        .filter_map(|&target| {
                            (target != first && components[target] == components[first])
                                .then_some(positions[target])
                        })
                        .collect()
                })
                .collect();
            pending.push((
                rest.iter().map(|&member| original[member]).collect(),
                remaining,
            ));
        }
    }
    unbounded
}
