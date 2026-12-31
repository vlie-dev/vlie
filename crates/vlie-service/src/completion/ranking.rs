// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How candidates are scored, ordered and cut to a list (SPC-0300).

use std::cmp::Ordering;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;

use super::names::{JAVA_STATEMENT_KEYWORDS, KOTLIN_STATEMENT_KEYWORDS};
use super::{CompletionItem, CompletionKind};

/// The most items a list holds (REQ-1347).
pub(super) const LIMIT: usize = 100;

/// What a deprecated candidate loses.
pub(super) const DEPRECATED_PENALTY: i32 = 50;

/// The most candidates a list is chosen from (REQ-1347).
pub(super) const GATHERED: usize = 1_000;

/// How near a name is to the cursor where a plain name is completed
/// (REQ-8775). A nearer group ranks above every candidate of a farther one,
/// whatever the numeric bonuses of its members.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Locality {
    /// A keyword, or a local or parameter in scope.
    Scope,
    /// A member of an enclosing class, or a member type the cursor sees
    /// without an import.
    Member,
    /// A type the file names without an import: its own, its package's, an
    /// imported one or an implicit one.
    Near,
    /// A type that needs an import or a qualified name.
    Remote,
}

impl Locality {
    /// The score a candidate of this group gains. The bands are wider than
    /// the spread of every other bonus and penalty, and the score is what
    /// orders the list, so the group holds wherever the list is sorted again.
    pub(super) const fn band(self) -> i32 {
        match self {
            Locality::Scope => 3_000,
            Locality::Member => 2_000,
            Locality::Near => 1_000,
            Locality::Remote => 0,
        }
    }

    /// The group of the type `item` that `types` offers: one that carries an
    /// import, or the qualified name its import would clash on, is remote.
    pub(super) fn of_type(item: &CompletionItem) -> Locality {
        if item.import.is_some() || item.insert.is_some() {
            Locality::Remote
        } else {
            Locality::Near
        }
    }

    /// Move `item` into this group.
    pub(super) fn place(self, mut item: CompletionItem) -> CompletionItem {
        item.score += self.band();
        item
    }
}

/// How `name` matches the typed prefix, as SPC-0300 scores it, or `None`
/// when it doesn't match at all.
pub(super) fn name_score(name: &str, prefix: &str, lowered: &str) -> Option<i32> {
    if prefix.is_empty() {
        return Some(0);
    }
    if name == prefix {
        return Some(30);
    }
    if name.starts_with(prefix) {
        return Some(22);
    }
    // Most of a classpath's names don't match, so an ASCII name is ruled out
    // before anything is allocated: the letters of every match below are in
    // the name in order.
    if name.is_ascii() && lowered.is_ascii() {
        let mut bytes = name.bytes();
        let in_order = |c: u8| bytes.any(|b| b.eq_ignore_ascii_case(&c));
        if !lowered.bytes().all(in_order) {
            return None;
        }
    }
    let lower = name.to_lowercase();
    if lower.starts_with(lowered) {
        return Some(20);
    }
    if crate::workspace_symbols::camel_case_matches(name, prefix) {
        return Some(10);
    }
    let mut chars = lower.chars();
    lowered.chars().all(|c| chars.any(|h| h == c)).then_some(5)
}

/// The points a candidate's project usage gives (SPC-0300): from the first
/// count that applies, the receiver's member count in a member access, else
/// the count for the expected class, else the overall count, `n` uses give
/// `min(25, round(8 * ln(1 + n)))`, enough to reorder candidates of one
/// locality and never enough to outrank a type match.
pub(super) fn usage_points(
    stats: &vlie_salsa::UsageCounts,
    receiver: Option<&SmolStr>,
    expected: Option<&SmolStr>,
    key: &SmolStr,
) -> i32 {
    let by = |table: &FxHashMap<(SmolStr, SmolStr), u32>, class: Option<&SmolStr>| {
        class.and_then(|c| table.get(&(c.clone(), key.clone())).copied())
    };
    let count = by(&stats.by_receiver, receiver)
        .or_else(|| by(&stats.by_expected, expected))
        .or_else(|| stats.overall.get(key).copied())
        .unwrap_or(0);
    let points = (8.0 * f64::from(count).ln_1p()).round();
    points.min(25.0) as i32
}

/// Rank distinct candidates, keep the best `GATHERED` of them whatever order
/// they were gathered in (REQ-1347), and reserve matching statement keywords
/// before the result cap or classpath checks drop lower-ranked items
/// (REQ-9318).
pub(super) fn rank_candidates(
    mut gathered: Vec<CompletionItem>,
    statement_start: bool,
    kotlin: bool,
) -> (Vec<CompletionItem>, Vec<CompletionItem>) {
    let keywords = match (statement_start, kotlin) {
        (false, _) => &[],
        (true, true) => KOTLIN_STATEMENT_KEYWORDS,
        (true, false) => JAVA_STATEMENT_KEYWORDS,
    };
    gathered.sort_by(by_rank);
    let mut seen = FxHashSet::default();
    let (mut required, mut rest) = (Vec::new(), Vec::new());
    for item in gathered {
        let reserved =
            item.kind == CompletionKind::Keyword && keywords.contains(&item.label.as_str());
        if !reserved && rest.len() == GATHERED {
            if keywords.is_empty() {
                break;
            }
            continue;
        }
        let distinct = (
            item.label.clone(),
            item.kind,
            item.detail.clone(),
            item.import.clone(),
        );
        if seen.insert(distinct) {
            if reserved {
                required.push(item);
            } else {
                rest.push(item);
            }
        }
    }
    rest.truncate(GATHERED - required.len());
    (required, rest)
}

/// The order of a list: the best score first, then by name.
pub(super) fn by_rank(a: &CompletionItem, b: &CompletionItem) -> Ordering {
    b.score.cmp(&a.score).then_with(|| a.label.cmp(&b.label))
}

/// Restore the reserved items, the statement keywords of a statement start
/// and the postfix templates, in rank order within the result limit.
pub(super) fn capped(
    mut items: Vec<CompletionItem>,
    required: Vec<CompletionItem>,
) -> Vec<CompletionItem> {
    // Reading a candidate's declaration can lower or raise its score.
    items.sort_by(by_rank);
    items.truncate(LIMIT - required.len());
    if !required.is_empty() {
        items.extend(required);
        items.sort_by(by_rank);
    }
    items
}
