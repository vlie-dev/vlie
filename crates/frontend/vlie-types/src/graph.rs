// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The dependency order of type parameters and inference variables that name
//! each other in their bounds.

#[cfg(test)]
thread_local! {
    /// How often [`strongly_connected_components`] entered a node, followed an
    /// edge or left a node on this thread.
    pub(crate) static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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
            #[cfg(test)]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_component_comes_after_the_ones_it_leads_to() {
        // 0 and 1 form a cycle that leads to 2, which 3 names as well.
        let component = strongly_connected_components(&[vec![1], vec![0, 2], vec![2], vec![2]]);
        assert_eq!(component[0], component[1]);
        assert!(component[2] < component[0]);
        assert!(component[2] < component[3]);
        assert_ne!(component[0], component[3]);
        assert!(strongly_connected_components(&[]).is_empty());
    }
}
