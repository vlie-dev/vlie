// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Daemon-wide content-addressed interner shared across sibling worktrees.
//!
//! Entries are partitioned by `(TenantId, RepoGroupId)` and keyed by
//! `(ContentHash, Language)`. Each live entry holds one immutable `Arc<str>`
//! source text and lazy lock-free slots for its `Arc<ItemTree>`s and
//! `Arc<WordFilter>`. The interner stores `Weak<InternedFile>` handles, so
//! dropping the last referencing session releases the entry immediately and
//! [`ContentInterner::prune`] removes the empty table slot.

use std::any::Any;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, Weak};

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use vlie_common::{ContentHash, Language, is_java_module_info_path};
use vlie_project::RepoGroupId;
use vlie_salsa::{SharedArtifacts, SharedContent};

/// Tenant partition key for the content-addressed interner.
///
/// A local per-user daemon uses [`TenantId::LOCAL`]; multi-user daemons pass
/// the authenticated tenant identifier so tenants never share interned texts
/// or derived artifacts.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TenantId(u64);

impl TenantId {
    /// The single local tenant for a per-user daemon.
    pub const LOCAL: Self = Self(0);

    /// Construct a tenant identifier for an explicit multi-user tenant.
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// Numeric tenant identifier.
    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Partition key isolating interned entries by tenant and repository group.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct InternerPartition {
    /// Owning tenant.
    pub tenant: TenantId,
    /// Canonical repository group identifier.
    pub repo_group: RepoGroupId,
}

impl InternerPartition {
    /// Construct a partition for `(tenant, repo_group)`.
    #[must_use]
    pub const fn new(tenant: TenantId, repo_group: RepoGroupId) -> Self {
        Self { tenant, repo_group }
    }
}

/// Content-addressed key within one [`InternerPartition`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct InternerKey {
    /// xxHash3-128 of the decoded UTF-8 text.
    pub content_hash: ContentHash,
    /// Source language of the file.
    pub language: Language,
}

/// One content-addressed file entry held in the daemon interner.
///
/// The text and cached artifacts are immutable once populated and are pure
/// functions of `(content_hash, language)`, with a separate item-tree slot
/// for the Java module descriptor entry point.
pub struct InternedFile {
    key: InternerKey,
    content: Arc<str>,
    item_tree: OnceLock<Arc<dyn Any + Send + Sync>>,
    module_tree: OnceLock<Arc<dyn Any + Send + Sync>>,
    word_filter: OnceLock<Arc<dyn Any + Send + Sync>>,
    /// Distinct live sessions holding this entry in their [`SessionRetention`].
    session_refs: AtomicUsize,
}

impl InternedFile {
    fn new(key: InternerKey, content: Arc<str>) -> Self {
        Self {
            key,
            content,
            item_tree: OnceLock::new(),
            module_tree: OnceLock::new(),
            word_filter: OnceLock::new(),
            session_refs: AtomicUsize::new(0),
        }
    }

    /// Content key of this entry.
    #[must_use]
    pub fn key(&self) -> InternerKey {
        self.key
    }

    /// Shared immutable source text.
    #[must_use]
    pub fn content(&self) -> Arc<str> {
        Arc::clone(&self.content)
    }

    /// Build a [`SharedContent`] handle to attach to a Salsa `SourceFile`.
    #[must_use]
    pub fn shared_content(self: &Arc<Self>) -> SharedContent {
        SharedContent {
            content_hash: self.key.content_hash,
            language: self.key.language,
            artifacts: Arc::clone(self) as Arc<dyn SharedArtifacts>,
        }
    }

    /// Whether an `Arc<ItemTree>` for the parser entry point selected by
    /// the file at `path` has already been cached on this entry.
    #[must_use]
    pub fn has_item_tree(&self, path: &Path) -> bool {
        let module_info = self.key.language == Language::Java
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(is_java_module_info_path);
        self.tree_slot(module_info).get().is_some()
    }

    fn tree_slot(&self, module_info: bool) -> &OnceLock<Arc<dyn Any + Send + Sync>> {
        if module_info {
            &self.module_tree
        } else {
            &self.item_tree
        }
    }

    /// Whether an `Arc<WordFilter>` has already been cached on this entry.
    #[must_use]
    pub fn has_word_filter(&self) -> bool {
        self.word_filter.get().is_some()
    }

    /// Number of distinct live sessions currently retaining this entry.
    #[must_use]
    pub fn session_ref_count(&self) -> usize {
        self.session_refs.load(Ordering::Relaxed)
    }
}

impl SharedArtifacts for InternedFile {
    fn item_tree(&self, module_info: bool) -> Option<Arc<dyn Any + Send + Sync>> {
        self.tree_slot(module_info).get().map(Arc::clone)
    }

    fn set_item_tree(&self, module_info: bool, tree: Arc<dyn Any + Send + Sync>) {
        drop(self.tree_slot(module_info).set(tree));
    }

    fn word_filter(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        self.word_filter.get().map(Arc::clone)
    }

    fn set_word_filter(&self, filter: Arc<dyn Any + Send + Sync>) {
        drop(self.word_filter.set(filter));
    }
}

/// Statistics for one [`InternerPartition`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct PartitionStats {
    /// Total live entries held by at least one session in this partition.
    pub live_entries: usize,
    /// Live entries retained by two or more distinct sessions in this partition.
    pub shared_entries: usize,
}

/// Per-session retention table keeping strong references to every distinct
/// [`InternedFile`] used by one workspace session.
///
/// Dropping a [`SessionRetention`] decrements `session_refs` without taking any
/// lock, and once the session's `VlieDatabase` and `Vfs` also drop, any entry
/// referenced only by that session is immediately deallocated.
pub struct SessionRetention {
    partition: InternerPartition,
    entries: FxHashMap<InternerKey, Arc<InternedFile>>,
}

impl SessionRetention {
    /// Start an empty retention table for `partition`.
    #[must_use]
    pub fn new(partition: InternerPartition) -> Self {
        Self {
            partition,
            entries: FxHashMap::default(),
        }
    }

    /// Partition this session belongs to.
    #[must_use]
    pub fn partition(&self) -> InternerPartition {
        self.partition
    }

    /// Retain `entry` for this session if not already retained.
    pub fn retain(&mut self, entry: Arc<InternedFile>) {
        let key = entry.key();
        if let std::collections::hash_map::Entry::Vacant(slot) = self.entries.entry(key) {
            entry.session_refs.fetch_add(1, Ordering::Relaxed);
            slot.insert(entry);
        }
    }

    /// Number of distinct interned entries retained by this session.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether this session retains no interned entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Number of entries in this session that are also retained by at least one
    /// other session in the same partition.
    #[must_use]
    pub fn shared_count(&self) -> usize {
        self.entries
            .values()
            .filter(|entry| entry.session_ref_count() >= 2)
            .count()
    }

    /// Release all retained entries from this session.
    pub fn clear(&mut self) {
        for (_, entry) in self.entries.drain() {
            entry.session_refs.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

impl Drop for SessionRetention {
    fn drop(&mut self) {
        self.clear();
    }
}

type PartitionMap = FxHashMap<InternerKey, Weak<InternedFile>>;

/// Daemon-wide content-addressed interner partitioned by `(TenantId, RepoGroupId)`.
#[derive(Default)]
pub struct ContentInterner {
    partitions: Mutex<FxHashMap<InternerPartition, PartitionMap>>,
}

impl ContentInterner {
    /// Create an empty daemon interner.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Look up an existing live entry for `(partition, key)`.
    #[must_use]
    pub fn get(&self, partition: InternerPartition, key: InternerKey) -> Option<Arc<InternedFile>> {
        let partitions = self.partitions.lock();
        partitions
            .get(&partition)
            .and_then(|table| table.get(&key))
            .and_then(Weak::upgrade)
    }

    /// Return the existing live entry for `(partition, content_hash, language)`
    /// or insert a new one holding `content`.
    #[must_use]
    pub fn intern(
        &self,
        partition: InternerPartition,
        content_hash: ContentHash,
        language: Language,
        content: Arc<str>,
    ) -> Arc<InternedFile> {
        let key = InternerKey {
            content_hash,
            language,
        };
        let mut partitions = self.partitions.lock();
        let table = partitions.entry(partition).or_default();
        if let Some(existing) = table.get(&key).and_then(Weak::upgrade) {
            return existing;
        }
        let entry = Arc::new(InternedFile::new(key, content));
        table.insert(key, Arc::downgrade(&entry));
        entry
    }

    /// Remove dead weak entries from `partition`, dropping the partition map
    /// itself once empty. Returns the number of dead slots removed.
    pub fn prune(&self, partition: InternerPartition) -> usize {
        let mut partitions = self.partitions.lock();
        let Some(table) = partitions.get_mut(&partition) else {
            return 0;
        };
        let before = table.len();
        table.retain(|_, weak| weak.strong_count() > 0);
        let removed = before - table.len();
        if table.is_empty() {
            partitions.remove(&partition);
        }
        removed
    }

    /// Prune dead weak entries across every partition.
    pub fn prune_all(&self) -> usize {
        let mut partitions = self.partitions.lock();
        let mut removed = 0;
        partitions.retain(|_, table| {
            let before = table.len();
            table.retain(|_, weak| weak.strong_count() > 0);
            removed += before - table.len();
            !table.is_empty()
        });
        removed
    }

    /// Live and shared entry counts for `partition`.
    #[must_use]
    pub fn partition_stats(&self, partition: InternerPartition) -> PartitionStats {
        let partitions = self.partitions.lock();
        let Some(table) = partitions.get(&partition) else {
            return PartitionStats::default();
        };
        let mut stats = PartitionStats::default();
        for weak in table.values() {
            if let Some(entry) = weak.upgrade() {
                stats.live_entries += 1;
                if entry.session_ref_count() >= 2 {
                    stats.shared_entries += 1;
                }
            }
        }
        stats
    }

    /// Number of stored slots (including unpruned dead weak entries) in
    /// `partition`, for reclamation tests.
    #[must_use]
    pub fn slot_count(&self, partition: InternerPartition) -> usize {
        self.partitions
            .lock()
            .get(&partition)
            .map_or(0, FxHashMap::len)
    }

    /// Total live entries across all partitions.
    #[must_use]
    pub fn total_live_entries(&self) -> usize {
        let partitions = self.partitions.lock();
        partitions
            .values()
            .flat_map(|table| table.values())
            .filter(|weak| weak.strong_count() > 0)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn group(name: &str) -> RepoGroupId {
        vlie_project::repo_group_id(Path::new(name))
    }

    #[test]
    fn interner_shares_within_partition_and_isolates_across_tenants_and_groups() {
        let interner = ContentInterner::new();
        let p1 = InternerPartition::new(TenantId::LOCAL, group("/repo-a"));
        let p2 = InternerPartition::new(TenantId::new(2), group("/repo-a"));
        let p3 = InternerPartition::new(TenantId::LOCAL, group("/repo-b"));

        let text = "class Shared {}";
        let hash = ContentHash::of(text);

        let e1 = interner.intern(p1, hash, Language::Java, Arc::from(text));
        let e1_again = interner.intern(p1, hash, Language::Java, Arc::from(text));
        assert!(Arc::ptr_eq(&e1, &e1_again));
        assert!(Arc::ptr_eq(&e1.content(), &e1_again.content()));

        let e_kotlin = interner.intern(p1, hash, Language::Kotlin, Arc::from(text));
        assert!(!Arc::ptr_eq(&e1, &e_kotlin));

        let e_tenant = interner.intern(p2, hash, Language::Java, Arc::from(text));
        assert!(!Arc::ptr_eq(&e1, &e_tenant));

        let e_group = interner.intern(p3, hash, Language::Java, Arc::from(text));
        assert!(!Arc::ptr_eq(&e1, &e_group));
    }

    #[test]
    fn dropping_session_releases_unique_entries_and_keeps_shared_ones() {
        let interner = ContentInterner::new();
        let partition = InternerPartition::new(TenantId::LOCAL, group("/repo-shared"));

        let shared_text = "class Common {}";
        let only_b_text = "class OnlyB {}";

        let mut session_a = SessionRetention::new(partition);
        let shared = interner.intern(
            partition,
            ContentHash::of(shared_text),
            Language::Java,
            Arc::from(shared_text),
        );
        session_a.retain(shared);
        assert_eq!(
            interner.partition_stats(partition),
            PartitionStats {
                live_entries: 1,
                shared_entries: 0,
            }
        );

        let mut session_b = SessionRetention::new(partition);
        let shared_b = interner.intern(
            partition,
            ContentHash::of(shared_text),
            Language::Java,
            Arc::from(shared_text),
        );
        let only_b = interner.intern(
            partition,
            ContentHash::of(only_b_text),
            Language::Java,
            Arc::from(only_b_text),
        );
        session_b.retain(shared_b);
        session_b.retain(only_b);
        assert_eq!(
            interner.partition_stats(partition),
            PartitionStats {
                live_entries: 2,
                shared_entries: 1,
            }
        );

        drop(session_b);
        assert_eq!(interner.prune(partition), 1);
        assert_eq!(interner.slot_count(partition), 1);
        assert_eq!(
            interner.partition_stats(partition),
            PartitionStats {
                live_entries: 1,
                shared_entries: 0,
            }
        );
        assert!(
            interner
                .get(
                    partition,
                    InternerKey {
                        content_hash: ContentHash::of(only_b_text),
                        language: Language::Java,
                    }
                )
                .is_none()
        );

        drop(session_a);
        assert_eq!(interner.prune(partition), 1);
        assert_eq!(interner.slot_count(partition), 0);
        assert_eq!(interner.total_live_entries(), 0);
    }
}
