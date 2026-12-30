// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Locate a body from declaration ranges without lowering unrelated functions.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use vlie_hir::{FunctionLoc, InnerClass, InnerStep};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, SourceFile};

type Owners<'db> = Vec<(TextRange, FunctionLoc<'db>)>;

pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    owner_ranges::set_lru_capacity(db, cap);
}

/// The declaration around the token before a gap owns it, including a
/// missing initializer after '='. Multiple field declarators can share a span.
pub(crate) fn bodies_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    site: &SyntaxNode,
) -> Vec<FunctionLoc<'db>> {
    let ranges = owner_ranges(db, file);
    let mut owners = Vec::new();
    for ancestor in site.ancestors() {
        let span = ancestor.text_range();
        let start = u32::from(span.start());
        let first = ranges.partition_point(|(lo, _, _)| *lo < start);
        for &(lo, hi, func) in &ranges[first..] {
            if lo != start {
                break;
            }
            if hi == u32::from(span.end()) {
                owners.push(func);
            }
        }
        if !owners.is_empty() {
            break;
        }
    }
    for owner in &mut owners {
        while let Some(child) = inner_owner(db, *owner, site.text_range().start()) {
            *owner = child;
        }
    }
    owners
}

/// Only the selected body's HIR knows the members of its local classes.
fn inner_owner<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    at: TextSize,
) -> Option<FunctionLoc<'db>> {
    let body = vlie_hir::function_body(db, func);
    let anonymous = body
        .body
        .anonymous_classes
        .iter()
        .enumerate()
        .map(|(i, c)| (InnerClass::Anonymous(i as u32), &c.methods, &c.bodies));
    let local = body
        .body
        .local_classes
        .iter()
        .enumerate()
        .map(|(i, c)| (InnerClass::Local(i as u32), &c.methods, &c.bodies));
    anonymous.chain(local).find_map(|(class, methods, bodies)| {
        // An accessor sits inside its property, which can be a part of the
        // class's initialization.
        let (member, _) = bodies
            .sites_at(methods, vlie_hir::body_base_offset(db, func))
            .filter(|(_, range)| range.contains(at))
            .min_by_key(|(_, range)| range.len())?;
        Some(func.child(db, InnerStep { class, member }))
    })
}

#[salsa::tracked(lru = 128, returns(clone))]
fn owner_ranges<'db>(db: &'db dyn Db, file: SourceFile) -> Arc<[(u32, u32, FunctionLoc<'db>)]> {
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let mut entries: Owners<'db> = vlie_hir::declared_bodies(db, file, &root)
        .into_iter()
        .map(|(func, node)| (node.text_range(), func))
        .collect();
    entries.extend(
        vlie_hir::annotation_sites(db, file, &root)
            .into_iter()
            .map(|(func, node)| (node.text_range(), func)),
    );
    if file.language(db) == vlie_common::Language::KotlinScript {
        entries.push((root.text_range(), FunctionLoc::script(db, file.file_id(db))));
    }
    entries.sort_by_key(|(range, _)| range.start());
    entries
        .into_iter()
        .map(|(range, func)| (range.start().into(), range.end().into(), func))
        .collect()
}
