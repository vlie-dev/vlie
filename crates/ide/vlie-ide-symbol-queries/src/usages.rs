// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The usage index (ADR-0452): each file's resolved type and member uses,
//! keyed by `SymbolId::index_key` (ADR-0455), with each use's context,
//! persisted with a stamp of the declarations they were resolved under.
//!
//! A fresh entry, one whose stamp still holds, answers find references and
//! completion's usage counts with no inference. A stale one is resolved again
//! on semantic demand, which is the confirmation REQ-7433 asks of every
//! reference result. Persistence can replace it with the new list.

use std::sync::Arc;

use rowan::TextRange;
use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;
use vlie_hir_queries::DefKind;
use vlie_item_tree::persist::PerFileIndex;
use vlie_salsa::{Db, SourceFile};
use vlie_store::{CheckoutId, Table};

use crate::references::{ArchivedReferenceKind, ReferenceKind, file_references_with_contexts};
use crate::symbol::{index_key, type_index_key};
use vlie_ide_invalidation::declarations::workspace_declaration_fingerprint;
use vlie_ide_invalidation::dependencies::{closure_fingerprint, has_untracked_dependency};
use vlie_ide_invalidation::portable::stored_range;

mod reference_keys;

/// One use of a type or member.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct Usage {
    /// The symbol it names, by its `SymbolId::index_key`.
    pub key: SmolStr,
    /// The name as the file spells it, or the operator that calls the symbol.
    #[serde(with = "stored_range")]
    #[rkyv(with = vlie_store::rkyv_with::Coordinate)]
    pub range: TextRange,
    /// How it uses the symbol.
    pub kind: ReferenceKind,
    /// At a member use, the index key of the receiver's class, or of the
    /// enclosing class for a use with no receiver.
    pub receiver: Option<SmolStr>,
    /// For a use that fills an argument or a declared local's initializer,
    /// the index key of the class it is expected to have.
    pub expected: Option<SmolStr>,
}

/// What a usage list was resolved under, which it stays fresh by.
#[derive(
    Copy,
    Clone,
    Debug,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub enum Stamp {
    /// The fingerprint of the declarations the file reaches through the
    /// names it spells, their supertypes included, and of those every file
    /// depends on, so a change to any other declaration leaves the list
    /// fresh.
    Closure(u64),
    /// The workspace declaration fingerprint, for a list with a dependency
    /// those names aren't known to lead to, so any declaration change makes it
    /// stale.
    Workspace(u64),
}

/// The uses one file makes, in source order, and the stamp they were
/// resolved under.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct FileUsages {
    /// The stamp the uses were resolved under.
    pub stamp: Stamp,
    /// The uses, in source order.
    pub usages: Box<[Usage]>,
}

impl FileUsages {
    /// The uses of the symbol `key` names.
    pub fn of<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a Usage> {
        self.usages.iter().filter(move |u| u.key == key)
    }
}

/// The uses of `file`: the stored list while the file's content and the
/// declarations it was resolved under are both unchanged, so it runs no
/// inference, and else the list resolved from the file's references.
///
/// A local is never in it, because only its own file names it.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn file_usages(db: &dyn Db, file: SourceFile) -> Arc<FileUsages> {
    if let Some(stored) = archived(db, file, |v| {
        rkyv::deserialize::<FileUsages, rkyv::rancor::Error>(v).ok()
    })
    .flatten()
    {
        return Arc::new(stored);
    }
    let (references, contexts) = file_references_with_contexts(db, file);
    let view = crate::navigation::symbol_view(db, file);
    let mut usages: Vec<Usage> = Vec::new();
    for (symbol, uses) in references.iter() {
        if matches!(symbol, DefKind::Local { .. }) {
            continue;
        }
        let Some(key) = index_key(db, view, symbol) else {
            continue;
        };
        for &(range, kind) in uses {
            let context = contexts.get(&range).copied().unwrap_or_default();
            usages.push(Usage {
                key: key.clone(),
                range,
                kind,
                receiver: context
                    .receiver
                    .and_then(|tid| type_index_key(db, view, tid)),
                expected: context
                    .expected
                    .and_then(|tid| type_index_key(db, view, tid)),
            });
        }
    }
    usages.sort_by(|a, b| {
        (a.range.start(), a.range.end(), &a.key, a.kind as u8).cmp(&(
            b.range.start(),
            b.range.end(),
            &b.key,
            b.kind as u8,
        ))
    });
    let stamp = if has_untracked_dependency(db, file) {
        Stamp::Workspace(workspace_declaration_fingerprint(db))
    } else {
        Stamp::Closure(closure_fingerprint(db, file))
    };
    Arc::new(FileUsages {
        stamp,
        usages: usages.into(),
    })
}

/// Keep at most `usages_cap` [`file_usages`] and `confirmed_cap` in-process
/// confirmed reference tables.
pub fn set_memo_capacity(db: &mut dyn Db, usages_cap: usize, confirmed_cap: usize) {
    file_usages::set_lru_capacity(db, usages_cap);
    reference_keys::set_memo_capacity(db, confirmed_cap);
}

/// The workspace's usage counts, summed from the files' usage lists, which
/// completion ranks by once the language server sets them as the
/// `CompletionStats` input (SPC-0300). A missing or stale list is resolved
/// only for a file that `resolve` admits. Two views of one path count once.
/// A Kotlin operator doesn't count, because it writes no name to complete.
pub fn usage_counts_for(
    db: &dyn Db,
    resolve: impl Fn(SourceFile) -> bool,
) -> vlie_salsa::UsageCounts {
    let mut counts = vlie_salsa::UsageCounts::default();
    let mut counted: FxHashSet<SmolStr> = FxHashSet::default();
    let files = db
        .workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default();
    for file in files {
        // A stored list is read without a query, so an edit would wait for
        // the whole workspace's.
        db.unwind_if_revision_cancelled();
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        if !counted.insert(source.path(db).clone()) {
            continue;
        }
        let mut add = |name: &str, receiver: Option<&str>, expected: Option<&str>| {
            *counts.overall.entry(name.into()).or_default() += 1;
            if let Some(r) = receiver {
                *counts
                    .by_receiver
                    .entry((r.into(), name.into()))
                    .or_default() += 1;
            }
            if let Some(e) = expected {
                *counts
                    .by_expected
                    .entry((e.into(), name.into()))
                    .or_default() += 1;
            }
        };
        if archived(db, source, |v| {
            for u in v.usages.iter() {
                if matches!(u.kind, ArchivedReferenceKind::Operator) {
                    continue;
                }
                add(
                    u.key.as_str(),
                    u.receiver.as_ref().map(|r| r.as_str()),
                    u.expected.as_ref().map(|e| e.as_str()),
                );
            }
        })
        .is_none()
            && resolve(source)
        {
            for u in file_usages(db, source).usages.iter() {
                if u.kind == ReferenceKind::Operator {
                    continue;
                }
                add(&u.key, u.receiver.as_deref(), u.expected.as_deref());
            }
        }
    }
    counts
}

/// The usage list as a per-file index in the workspace store.
pub struct UsageIndex;

impl PerFileIndex for UsageIndex {
    const TABLE: Table = Table::Usage;
    /// Archived usage lists, each with its [`Stamp`].
    /// 7 holds one list per compilation view of a shared source.
    /// 8 includes Kotlin import usages without the import keyword.
    /// 9 includes package-qualified Kotlin source properties.
    /// 10 includes short Kotlin string-template references.
    /// 11 stamps a list with the declarations its file reaches, or with the
    /// whole workspace's where they can't be told.
    /// 12 includes the Kotlin operators that call a function by convention.
    /// 13 includes the calls of `for`, `by`, destructuring and `invoke`.
    /// 14 includes resolved Kotlin constructor calls, including implicit calls.
    /// 15 uses canonical JVM and metadata usage keys.
    /// 16 includes the Kotlin writes that call a Java setter, and the names
    /// after `?.`.
    /// 17 includes annotation names and Java annotation element keys.
    /// 18 holds one list per state of the declarations some checkout has.
    /// 19 records type references to aliases under their own identity.
    /// 20 records alias expression and annotation uses.
    /// 22 includes the calls whose trailing lambda has a label or an
    /// annotation.
    /// 23 includes the services and providers of module declarations, and the
    /// imports that name a static through a class that inherits it.
    /// 24 erases source method and constructor type parameters through
    /// their declared leftmost bounds, including bounded arrays and aliases.
    /// 25 resolves enclosing type-parameter bounds in the class that declared them.
    const FORMAT_VERSION: u32 = 25;
    const NEEDS_CURRENT_CHECK: bool = true;
    type Value = StoredUsages;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<StoredUsages> {
        Arc::new(StoredUsages {
            lists: vec![HeldUsages {
                checkouts: Vec::new(),
                list: file_usages(db, file).as_ref().clone(),
            }],
        })
    }

    fn is_current(db: &dyn Db, file: SourceFile, checkout: &CheckoutId) -> bool {
        fresh_list(db, file, |held| held.checkouts.contains(checkout)) == Some(true)
    }

    /// Give `checkout` the current list, and drop its previous one unless
    /// another checkout that holds the file's text still reads that.
    fn merge(
        stored: Option<StoredUsages>,
        current: StoredUsages,
        checkout: &CheckoutId,
        holders: &FxHashSet<CheckoutId>,
    ) -> StoredUsages {
        let mut lists = stored.map(|stored| stored.lists).unwrap_or_default();
        retain_claims(&mut lists, |other| {
            other != checkout && holders.contains(other)
        });
        for mut held in current.lists {
            let same = lists.iter_mut().find(|l| l.list.stamp == held.list.stamp);
            if let Some(same) = same {
                same.checkouts.push(*checkout);
            } else {
                held.checkouts = vec![*checkout];
                lists.push(held);
            }
        }
        lists.retain(|held| !held.checkouts.is_empty());
        StoredUsages { lists }
    }

    fn retire(mut stored: StoredUsages, holders: &FxHashSet<CheckoutId>) -> Option<StoredUsages> {
        retain_claims(&mut stored.lists, |checkout| holders.contains(checkout));
        stored.lists.retain(|held| !held.checkouts.is_empty());
        (!stored.lists.is_empty()).then_some(stored)
    }
}

/// Drop from `lists` each claim of a checkout `keep` rejects.
fn retain_claims(lists: &mut [HeldUsages], keep: impl Fn(&CheckoutId) -> bool) {
    for held in lists {
        held.checkouts.retain(&keep);
    }
}

/// The usage lists stored for one content of a file. Checkouts that share the
/// store can hold that content among different declarations, so each has the
/// list resolved under its own, and those whose declarations are the same
/// share one.
#[derive(Clone, Debug, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
pub struct StoredUsages {
    /// The lists, no two with one stamp.
    pub lists: Vec<HeldUsages>,
}

/// A usage list and the checkouts that read it.
#[derive(Clone, Debug, PartialEq, Eq, rkyv::Archive, rkyv::Serialize, rkyv::Deserialize)]
pub struct HeldUsages {
    /// Checkouts currently holding a claim on this usage list.
    pub checkouts: Vec<CheckoutId>,
    /// The recorded usage list.
    pub list: FileUsages,
}

impl ArchivedStamp {
    fn native(&self) -> Stamp {
        match self {
            ArchivedStamp::Closure(stamp) => Stamp::Closure(stamp.to_native()),
            ArchivedStamp::Workspace(stamp) => Stamp::Workspace(stamp.to_native()),
        }
    }
}

/// Read in place the stored list of `file` whose stamp holds, whichever
/// checkout wrote it. Only the fingerprints the stamps name are read, so a
/// declaration change outside a closure leaves a list stamped with it as it
/// was.
fn fresh_list<R>(
    db: &dyn Db,
    file: SourceFile,
    f: impl FnOnce(&ArchivedHeldUsages) -> R,
) -> Option<R> {
    // The callbacks read the store and must call no query.
    let stamps = vlie_item_tree::persist::with_archived::<UsageIndex, _>(db, file, |stored| {
        let stamps = stored.lists.iter().map(|held| held.list.stamp.native());
        stamps.collect::<Vec<_>>()
    })?;
    let fresh = stamps.into_iter().find(|stamp| match *stamp {
        Stamp::Closure(stamp) => stamp == closure_fingerprint(db, file),
        Stamp::Workspace(stamp) => stamp == workspace_declaration_fingerprint(db),
    })?;
    // A peer may have rewritten the value since, so the list is found again.
    vlie_item_tree::persist::with_archived::<UsageIndex, _>(db, file, |stored| {
        let mut lists = stored.lists.iter();
        lists.find(|held| held.list.stamp.native() == fresh).map(f)
    })
    .flatten()
}

/// Read `file`'s stored list in place, while its stamp holds.
pub fn archived<R>(
    db: &dyn Db,
    file: SourceFile,
    f: impl FnOnce(&ArchivedFileUsages) -> R,
) -> Option<R> {
    fresh_list(db, file, |held| f(&held.list))
}

pub(crate) fn for_key(
    db: &dyn Db,
    file: SourceFile,
    key: &str,
    work: &mut crate::references::SearchWork,
    mut emit: impl FnMut(TextRange, ReferenceKind),
) {
    let started = work.start();
    let archived = archived(db, file, |v| {
        for usage in v.usages.iter().filter(|u| u.key.as_str() == key) {
            if let Ok(kind) = rkyv::deserialize::<ReferenceKind, rkyv::rancor::Error>(&usage.kind) {
                emit((&usage.range).into(), kind);
            }
        }
    });
    work.store += crate::references::SearchWork::elapsed(started);
    if archived.is_some() {
        work.archived += 1;
        return;
    }
    let started = work.start();
    if reference_keys::for_key(db, file, key, emit) {
        work.cached += 1;
    } else {
        work.resolved += 1;
    }
    work.resolution += crate::references::SearchWork::elapsed(started);
}
