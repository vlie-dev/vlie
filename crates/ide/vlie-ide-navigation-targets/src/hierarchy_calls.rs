// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incoming and outgoing call hierarchy queries (REQ-9847, REQ-9848).

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use salsa::Database as _;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::DefKind;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::VlieDatabase;

use crate::navigation::{declared_here, def_target, header_name};
use crate::range_tree::RangeTree;
use crate::references::{file_references, find_references_in};

use crate::hierarchy::{HierarchyItem, is_call, is_callable};
use crate::navigation_ext::callable_item_in;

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
pub fn incoming_calls(db: &VlieDatabase, symbol: &DefKind<'_>) -> Vec<Call> {
    incoming_calls_in(db, ClassViewKey::POOL, symbol)
}

/// The callers of a symbol in the class view that supplied its member index.
pub fn incoming_calls_in<'db>(
    db: &'db VlieDatabase,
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
        let mut declarations: Option<RangeTree<SyntaxNode>> = None;
        let caller_view = crate::navigation::symbol_view(db, source);
        for (i, reference) in group.iter().enumerate() {
            if i.is_multiple_of(1024) {
                db.unwind_if_revision_cancelled();
            }
            if !is_call(symbol, reference.kind) {
                continue;
            }
            let declarations = declarations.get_or_insert_with(|| {
                let parse = vlie_parse_queries::queries::diet_cst(db, source);
                let root = SyntaxNode::new_root(parse.green().clone());
                RangeTree::new(
                    vlie_item_tree::declaration_nodes(&root, source.language(db))
                        .into_iter()
                        .map(|node| (node.text_range(), node))
                        .collect(),
                )
            });
            let caller = declarations
                .enclosing(reference.range)
                .find_map(|node| declared_here(db, source, &header_name(node)?));
            let Some(caller) = caller else {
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

/// The calls `symbol`'s declaration makes, grouped by callee, in source
/// order (REQ-9848). A library declaration has no body, so it makes none.
pub fn outgoing_calls(db: &VlieDatabase, symbol: &DefKind<'_>) -> Vec<Call> {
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
