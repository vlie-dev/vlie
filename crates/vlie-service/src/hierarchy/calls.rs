// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incoming and outgoing call hierarchy queries (REQ-9847, REQ-9848).

use std::cmp::Reverse;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use vlie_def::ClassViewKey;
use vlie_hir::DefKind;
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, SourceFile};

use crate::navigation::{declared_here, def_target, header_name};
use crate::references::{file_references, find_references_in};

use super::{HierarchyItem, callable_item_in, is_call, is_callable};

/// One call between two hierarchy entries, with the ranges of the call
/// names in the caller's file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    /// The other end of the call: the caller for an incoming call, the
    /// callee for an outgoing one.
    pub item: HierarchyItem,
    /// The calls' names, in the caller's file.
    pub from_ranges: Vec<TextRange>,
}

/// The callers of `symbol`, grouped by the declaration each call sits in,
/// method and constructor references, operators and writes through an
/// accessor included (REQ-9847).
pub fn incoming_calls(db: &dyn Db, symbol: &DefKind<'_>) -> Vec<Call> {
    incoming_calls_in(db, ClassViewKey::POOL, symbol)
}

/// The callers of a symbol in the class view that supplied its member index.
pub fn incoming_calls_in<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Vec<Call> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return Vec::new();
    }
    let references = find_references_in(db, view, symbol, false);
    let mut calls: Vec<Call> = Vec::new();
    let mut by_caller: FxHashMap<DefKind<'_>, usize> = FxHashMap::default();
    for group in references.chunk_by(|a, b| a.file == b.file) {
        db.unwind_if_revision_cancelled();
        let file = group[0].file;
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        let mut decl_tree: Option<DeclTree> = None;
        let caller_view = crate::navigation::symbol_view(db, source);
        for (i, reference) in group.iter().enumerate() {
            if i.is_multiple_of(1024) {
                db.unwind_if_revision_cancelled();
            }
            if !is_call(symbol, reference.kind) {
                continue;
            }
            let tree = decl_tree.get_or_insert_with(|| {
                let parse = vlie_parser::queries::expanded_cst(db, source);
                let root = SyntaxNode::new_root(parse.green().clone());
                DeclTree::new(vlie_def::declaration_nodes(&root, source.language(db)))
            });
            let Some(caller) = tree.enclosing_declaration(db, source, reference.range) else {
                continue;
            };
            if let Some(&index) = by_caller.get(&caller) {
                calls[index].from_ranges.push(reference.range);
                continue;
            }
            if let Some(item) = callable_item_in(db, caller_view, &caller) {
                let index = calls.len();
                by_caller.insert(caller, index);
                calls.push(Call {
                    item,
                    from_ranges: vec![reference.range],
                });
            }
        }
    }
    calls
}

/// Containment tree over one file's declaration nodes, built once in
/// O(D log D) so each reference finds its enclosing declaration in O(log D).
struct DeclTree {
    nodes: Vec<DeclNode>,
    roots: Vec<usize>,
}

struct DeclNode {
    node: SyntaxNode,
    range: TextRange,
    parent: Option<usize>,
    children: Vec<usize>,
}

impl DeclTree {
    fn new(mut decl_nodes: Vec<SyntaxNode>) -> Self {
        decl_nodes.sort_by_key(|n| {
            let range = n.text_range();
            (range.start(), Reverse(range.end()))
        });
        let mut nodes: Vec<DeclNode> = Vec::with_capacity(decl_nodes.len());
        let mut roots: Vec<usize> = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        for node in decl_nodes {
            let range = node.text_range();
            while let Some(&top) = stack.last() {
                if nodes[top].range.contains_range(range) {
                    break;
                }
                stack.pop();
            }
            let parent = stack.last().copied();
            let index = nodes.len();
            nodes.push(DeclNode {
                node,
                range,
                parent,
                children: Vec::new(),
            });
            if let Some(parent) = parent {
                nodes[parent].children.push(index);
            } else {
                roots.push(index);
            }
            stack.push(index);
        }
        Self { nodes, roots }
    }

    fn enclosing_declaration<'db>(
        &self,
        db: &'db dyn Db,
        file: SourceFile,
        range: TextRange,
    ) -> Option<DefKind<'db>> {
        let mut current = self.find_in(&self.roots, range)?;
        while let Some(child) = self.find_in(&self.nodes[current].children, range) {
            current = child;
        }
        let mut cursor = Some(current);
        while let Some(index) = cursor {
            if let Some(name) = header_name(&self.nodes[index].node)
                && let Some(declared) = declared_here(db, file, &name)
            {
                return Some(declared);
            }
            cursor = self.nodes[index].parent;
        }
        None
    }

    fn find_in(&self, list: &[usize], query: TextRange) -> Option<usize> {
        let pos = list.partition_point(|&idx| self.nodes[idx].range.start() <= query.start());
        let candidate = *list.get(pos.checked_sub(1)?)?;
        self.nodes[candidate]
            .range
            .contains_range(query)
            .then_some(candidate)
    }
}

/// The calls `symbol`'s declaration makes, grouped by callee, in source
/// order (REQ-9848). A library declaration has no body, so it makes none.
pub fn outgoing_calls(db: &dyn Db, symbol: &DefKind<'_>) -> Vec<Call> {
    if !crate::semantic(db) {
        return Vec::new();
    }
    let Some(target) = def_target(db, symbol) else {
        return Vec::new();
    };
    let Some(source) = db.lookup_file(target.file) else {
        return Vec::new();
    };
    let index = file_references(db, source);
    let mut calls: Vec<(TextSize, Call)> = index
        .iter()
        .filter(|(callee, _)| is_callable(callee))
        .filter_map(|(callee, refs)| {
            let mut from_ranges: Vec<TextRange> = refs
                .iter()
                .filter(|(range, kind)| {
                    is_call(callee, *kind) && target.full_range.contains_range(*range)
                })
                .map(|(range, _)| *range)
                .collect();
            from_ranges.sort_by_key(|range| (range.start(), range.end()));
            from_ranges.dedup();
            let first = from_ranges.first()?.start();
            let item = callable_item_in(db, crate::navigation::symbol_view(db, source), callee)?;
            Some((first, Call { item, from_ranges }))
        })
        .collect();
    calls.sort_by(|(a_first, a_call), (b_first, b_call)| {
        (
            *a_first,
            a_call.item.name.as_str(),
            a_call.item.detail.as_str(),
            a_call.item.symbol.as_ref().map(|s| s.key.as_str()),
        )
            .cmp(&(
                *b_first,
                b_call.item.name.as_str(),
                b_call.item.detail.as_str(),
                b_call.item.symbol.as_ref().map(|s| s.key.as_str()),
            ))
    });
    calls.into_iter().map(|(_, call)| call).collect()
}
