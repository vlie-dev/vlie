// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A workspace-wide read's answer: some items and how many there are.

use crate::api::{Type, field, record};
use std::sync::Arc;

use starlark::values::list::AllocList;
use starlark::values::structs::AllocStruct;
use starlark::values::{Heap, Value};

use crate::run::{Run, refuse};

/// The most items a call returns, which the script sets.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Limit(usize);

impl Limit {
    pub(crate) fn new(limit: i32) -> starlark::Result<Limit> {
        match usize::try_from(limit) {
            Ok(limit) if limit > 0 => Ok(Limit(limit)),
            _ => Err(refuse(format!("`limit` must be at least 1, not {limit}"))),
        }
    }
}

/// The first items of an answer and its full length (REQ-0786).
#[derive(Debug)]
pub(crate) struct Page<T> {
    items: Vec<T>,
    total: usize,
}

impl<T> Page<T> {
    /// `items`, already in order, of which there are `total`.
    pub(crate) fn new(mut items: Vec<T>, total: usize, limit: Limit) -> Page<T> {
        items.truncate(limit.0);
        Page { items, total }
    }

    /// Whether some of the answer is left out.
    pub(crate) fn is_truncated(&self) -> bool {
        self.items.len() < self.total
    }

    /// The struct a script reads, charged per item.
    pub(crate) fn alloc<'v>(
        self,
        run: &Arc<Run>,
        heap: Heap<'v>,
        item: impl FnMut(T) -> Value<'v>,
    ) -> Value<'v> {
        let (items, count) = self.alloc_parts(run, heap, item);
        heap.alloc(AllocStruct([("items", items)].into_iter().chain(count)))
    }

    /// The list of items, charged per item, and the fields that say how much
    /// of the answer it is, for a struct that has fields of its own.
    pub(crate) fn alloc_parts<'v>(
        self,
        run: &Arc<Run>,
        heap: Heap<'v>,
        item: impl FnMut(T) -> Value<'v>,
    ) -> (Value<'v>, [(&'static str, Value<'v>); 2]) {
        let truncated = self.is_truncated();
        run.charge_items(self.items.len() as u64);
        let items: Vec<Value<'v>> = self.items.into_iter().map(item).collect();
        let count = [
            ("total", heap.alloc(self.total as u64)),
            ("truncated", Value::new_bool(truncated)),
        ];
        (heap.alloc(AllocList(items)), count)
    }
}

/// The page of `items` in the order of `key`, equal items given once.
pub(crate) fn sorted_page<T, K: Ord>(
    items: Vec<T>,
    limit: Limit,
    key: impl Fn(&T) -> K,
) -> Page<T> {
    let mut keyed: Vec<(K, T)> = items.into_iter().map(|item| (key(&item), item)).collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    keyed.dedup_by(|a, b| a.0 == b.0);
    let total = keyed.len();
    Page::new(
        keyed.into_iter().map(|(_, item)| item).collect(),
        total,
        limit,
    )
}

/// The declaration of `Page`.
pub(crate) const PAGE: Type = record(
    "Page",
    "Part of a longer answer.",
    "workspace.find(\"p.Shape\")",
    &[
        field("items", "list[any]", "The items."),
        field("total", "int", "How many there are in all."),
        field("truncated", "bool", "Whether some are left out."),
    ],
);
