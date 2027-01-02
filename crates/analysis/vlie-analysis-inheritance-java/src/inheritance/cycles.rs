// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Iterative cycle detection over Java supertype and enclosing-class graphs.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_salsa::TypeId;

/// Simulates declaration-ordered supertype completion (completing enclosing
/// classes outer-first before each member supertype) and non-cyclic hierarchy
/// checking across `ordered` (`JLS 8.1.4`, `9.1.3`, `REQ-4750`).
pub(super) fn cyclic_owners_in_subgraph<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ordered: &[TypeId<'db>],
) -> FxHashSet<TypeId<'db>> {
    let mut state = CycleCheckState {
        db,
        view,
        in_subgraph: ordered.iter().copied().collect(),
        in_hierarchy: FxHashSet::default(),
        completed: FxHashSet::default(),
        acyclic: FxHashSet::default(),
        cyclic: FxHashSet::default(),
        super_map: FxHashMap::default(),
        stack: Vec::new(),
        stack_pos: FxHashMap::default(),
    };
    for &decl in ordered {
        state.complete(decl);
    }
    state.cyclic
}

struct CycleCheckState<'db> {
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    in_subgraph: FxHashSet<TypeId<'db>>,
    in_hierarchy: FxHashSet<TypeId<'db>>,
    completed: FxHashSet<TypeId<'db>>,
    acyclic: FxHashSet<TypeId<'db>>,
    cyclic: FxHashSet<TypeId<'db>>,
    super_map: FxHashMap<TypeId<'db>, Vec<TypeId<'db>>>,
    stack: Vec<(TypeId<'db>, bool)>,
    stack_pos: FxHashMap<TypeId<'db>, usize>,
}

impl<'db> CycleCheckState<'db> {
    fn enclosing_chain_outer_first(&self, tid: TypeId<'db>) -> Vec<TypeId<'db>> {
        let mut chain = Vec::new();
        let mut seen = FxHashSet::default();
        let mut cur = tid;
        while seen.insert(cur) {
            let Some(enc) = member_enclosing_class(self.db, self.view, cur) else {
                break;
            };
            if !self.in_subgraph.contains(&enc) {
                break;
            }
            chain.push(enc);
            cur = enc;
        }
        chain.reverse();
        chain
    }

    /// Iteratively completes `root` and checks its supertype/enclosing
    /// hierarchy on an explicit heap frame stack so arbitrarily deep
    /// inheritance chains never overflow the Rust call stack (`REQ-9889`).
    fn complete(&mut self, root: TypeId<'db>) {
        enum Frame<'db> {
            CompleteEnter(TypeId<'db>),
            CompleteAfterSupers {
                tid: TypeId<'db>,
                resolved: Vec<TypeId<'db>>,
            },
            CheckEnter {
                tid: TypeId<'db>,
                with_enclosing: bool,
                keep_result: bool,
            },
            CheckAfterEnclosing {
                tid: TypeId<'db>,
                prev_via: Option<bool>,
                had_enclosing: bool,
                keep_result: bool,
            },
            CheckAfterComplete {
                tid: TypeId<'db>,
                complete_flag: bool,
                keep_result: bool,
            },
            CheckSupers {
                tid: TypeId<'db>,
                supers: Vec<TypeId<'db>>,
                next: usize,
                complete_flag: bool,
                keep_result: bool,
            },
        }

        let mut frames = vec![Frame::CompleteEnter(root)];
        let mut results: Vec<bool> = Vec::new();
        while let Some(frame) = frames.pop() {
            match frame {
                Frame::CompleteEnter(tid) => {
                    if !self.in_subgraph.contains(&tid)
                        || self.completed.contains(&tid)
                        || self.in_hierarchy.contains(&tid)
                    {
                        continue;
                    }
                    self.in_hierarchy.insert(tid);
                    let resolved: Vec<TypeId<'db>> =
                        vlie_name_resolution::direct_supertypes_in(self.db, self.view, tid)
                            .iter()
                            .filter(|sid| self.in_subgraph.contains(sid))
                            .collect();
                    frames.push(Frame::CompleteAfterSupers {
                        tid,
                        resolved: resolved.clone(),
                    });
                    for sid in resolved.into_iter().rev() {
                        frames.push(Frame::CompleteEnter(sid));
                        for outer in self.enclosing_chain_outer_first(sid).into_iter().rev() {
                            frames.push(Frame::CompleteEnter(outer));
                        }
                    }
                }
                Frame::CompleteAfterSupers { tid, resolved } => {
                    self.in_hierarchy.remove(&tid);
                    self.completed.insert(tid);
                    if !self.acyclic.contains(&tid) {
                        self.super_map.insert(tid, resolved);
                    }
                    frames.push(Frame::CheckEnter {
                        tid,
                        with_enclosing: false,
                        keep_result: false,
                    });
                }
                Frame::CheckEnter {
                    tid,
                    with_enclosing,
                    keep_result,
                } => {
                    if !self.in_subgraph.contains(&tid) || self.cyclic.contains(&tid) {
                        if keep_result {
                            results.push(true);
                        }
                        continue;
                    }
                    if with_enclosing
                        && let Some(enc) = member_enclosing_class(self.db, self.view, tid)
                        && self.in_subgraph.contains(&enc)
                    {
                        let prev_via = self.stack.last().map(|&(_, via)| via);
                        if let Some(top) = self.stack.last_mut() {
                            top.1 = true;
                        }
                        frames.push(Frame::CheckAfterEnclosing {
                            tid,
                            prev_via,
                            had_enclosing: true,
                            keep_result,
                        });
                        frames.push(Frame::CheckEnter {
                            tid: enc,
                            with_enclosing: true,
                            keep_result: true,
                        });
                    } else {
                        frames.push(Frame::CheckAfterEnclosing {
                            tid,
                            prev_via: None,
                            had_enclosing: false,
                            keep_result,
                        });
                    }
                }
                Frame::CheckAfterEnclosing {
                    tid,
                    prev_via,
                    had_enclosing,
                    keep_result,
                } => {
                    let complete_flag = if had_enclosing {
                        let ok = results.pop().unwrap_or(true);
                        if let (Some(top), Some(was)) = (self.stack.last_mut(), prev_via) {
                            top.1 = was;
                        }
                        ok
                    } else {
                        true
                    };
                    if self.acyclic.contains(&tid) {
                        if keep_result {
                            results.push(complete_flag);
                        }
                        continue;
                    }
                    if let Some(&s_idx) = self.stack_pos.get(&tid) {
                        let owner = if s_idx + 1 < self.stack.len() && self.stack[s_idx].1 {
                            self.stack[s_idx + 1].0
                        } else {
                            self.stack[s_idx].0
                        };
                        self.cyclic.insert(owner);
                        for &(n, _) in &self.stack[s_idx..] {
                            self.acyclic.insert(n);
                            self.super_map.remove(&n);
                        }
                        if keep_result {
                            results.push(false);
                        }
                        continue;
                    }
                    if self.in_hierarchy.contains(&tid) {
                        if keep_result {
                            results.push(false);
                        }
                        continue;
                    }
                    frames.push(Frame::CheckAfterComplete {
                        tid,
                        complete_flag,
                        keep_result,
                    });
                    if !self.completed.contains(&tid) {
                        frames.push(Frame::CompleteEnter(tid));
                    }
                }
                Frame::CheckAfterComplete {
                    tid,
                    complete_flag,
                    keep_result,
                } => {
                    if self.acyclic.contains(&tid) {
                        if keep_result {
                            results.push(complete_flag);
                        }
                        continue;
                    }
                    let supers = self.super_map.get(&tid).cloned().unwrap_or_default();
                    self.stack_pos.insert(tid, self.stack.len());
                    self.stack.push((tid, false));
                    frames.push(Frame::CheckSupers {
                        tid,
                        supers,
                        next: 0,
                        complete_flag,
                        keep_result,
                    });
                }
                Frame::CheckSupers {
                    tid,
                    supers,
                    next,
                    mut complete_flag,
                    keep_result,
                } => {
                    if next > 0 {
                        let ok = results.pop().unwrap_or(true);
                        complete_flag = ok && complete_flag;
                    }
                    if next < supers.len() {
                        let sid = supers[next];
                        if let Some(top) = self.stack.last_mut() {
                            top.1 = false;
                        }
                        frames.push(Frame::CheckSupers {
                            tid,
                            supers,
                            next: next + 1,
                            complete_flag,
                            keep_result,
                        });
                        frames.push(Frame::CheckEnter {
                            tid: sid,
                            with_enclosing: true,
                            keep_result: true,
                        });
                    } else {
                        if let Some((popped, _)) = self.stack.pop() {
                            self.stack_pos.remove(&popped);
                        }
                        if complete_flag || self.cyclic.contains(&tid) {
                            self.acyclic.insert(tid);
                        }
                        if keep_result {
                            results.push(complete_flag);
                        }
                    }
                }
            }
        }
    }
}

/// The enclosing class that declares `tid` as a member type, if any. A
/// statement-local class declared directly inside a method block has no
/// member-type owner.
pub(super) fn member_enclosing_class<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> Option<TypeId<'db>> {
    if matches!(tid.origin(db), vlie_salsa::DeclOrigin::Local { .. }) {
        let (func, index) = vlie_hir_queries::declaring_body(db, tid)?;
        let body = &vlie_hir_queries::function_body(db, func).body;
        let parent = body.local_classes.get(index as usize)?.parent_local_index?;
        return vlie_hir_queries::local_class_type_id(db, body, func, parent);
    }
    vlie_declaration_index::enclosing_class_type_id_in(db, view, tid)
}
