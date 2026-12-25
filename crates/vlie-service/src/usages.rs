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
use serde::{Deserialize, Serialize};
use smol_str::SmolStr;
use vlie_def::persist::PerFileIndex;
use vlie_hir::DefKind;
use vlie_salsa::{Db, SourceFile};
use vlie_store::Table;

use crate::declarations::workspace_declaration_fingerprint;
use crate::dependencies::{closure_fingerprint, has_untracked_dependency};
use crate::references::{ArchivedReferenceKind, ReferenceKind, file_references_with_contexts};
use crate::symbol::{index_key, type_index_key};
use crate::workspace_symbols::stored_range;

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
#[salsa::tracked(returns(clone))]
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
    usages.sort_by(|a, b| (a.range.start(), &a.key).cmp(&(b.range.start(), &b.key)));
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

/// The workspace's usage counts, summed from every file's usage list, which
/// completion ranks by once the language server sets them as the
/// `CompletionStats` input (SPC-0300). Two views of one file count once. A
/// Kotlin operator doesn't count, because it writes no name to complete.
///
/// An explicit collection resolves missing or stale lists for every file.
pub fn usage_counts(db: &dyn Db) -> vlie_salsa::UsageCounts {
    usage_counts_for(db, |_| true)
}

/// Aggregate current archives and resolve missing or stale lists only for
/// files admitted by `resolve`. Two views of one logical path count once.
pub fn usage_counts_for(
    db: &dyn Db,
    resolve: impl Fn(SourceFile) -> bool,
) -> vlie_salsa::UsageCounts {
    let mut counts = vlie_salsa::UsageCounts::default();
    let mut counted: rustc_hash::FxHashSet<SmolStr> = rustc_hash::FxHashSet::default();
    let files = db
        .workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default();
    for file in files {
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
    const FORMAT_VERSION: u32 = 17;
    const NEEDS_CURRENT_CHECK: bool = true;
    /// Each compilation resolves a shared source against its own classpath.
    const PER_COMPILATION: bool = true;
    type Value = FileUsages;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<FileUsages> {
        file_usages(db, file)
    }

    fn is_current(db: &dyn Db, file: SourceFile) -> bool {
        archived(db, file, |_| ()).is_some()
    }
}

/// Read `file`'s stored list in place, while its stamp holds. Only the
/// fingerprint the stamp names is read, so a declaration change outside a
/// closure leaves a list stamped with it as it was.
fn archived<R>(
    db: &dyn Db,
    file: SourceFile,
    f: impl FnOnce(&ArchivedFileUsages) -> R,
) -> Option<R> {
    // The callbacks read the store and must call no query.
    let stamp = vlie_def::persist::with_archived::<UsageIndex, _>(db, file, |v| match &v.stamp {
        ArchivedStamp::Closure(stamp) => Stamp::Closure(stamp.to_native()),
        ArchivedStamp::Workspace(stamp) => Stamp::Workspace(stamp.to_native()),
    })?;
    let fresh = match stamp {
        Stamp::Closure(stamp) => stamp == closure_fingerprint(db, file),
        Stamp::Workspace(stamp) => stamp == workspace_declaration_fingerprint(db),
    };
    if !fresh {
        return None;
    }
    vlie_def::persist::with_archived::<UsageIndex, _>(db, file, f)
}

pub(crate) fn for_key(
    db: &dyn Db,
    file: SourceFile,
    key: &str,
    mut emit: impl FnMut(TextRange, ReferenceKind),
) {
    if archived(db, file, |v| {
        for usage in v.usages.iter().filter(|u| u.key.as_str() == key) {
            if let Ok(kind) = rkyv::deserialize::<ReferenceKind, rkyv::rancor::Error>(&usage.kind) {
                emit((&usage.range).into(), kind);
            }
        }
    })
    .is_none()
    {
        for u in file_usages(db, file).of(key) {
            emit(u.range, u.kind);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use parking_lot::Mutex;
    use rowan::TextSize;
    use salsa::Setter;
    use vlie_common::{ContentHash, FileId};
    use vlie_salsa::{AvailabilityLevel, Language, VlieDatabase, Workspace};

    use super::*;
    use crate::references::find_references;

    const LIB: &str =
        "package p;\npublic class Lib { public static int twice(int v) { return v; } }";
    const USER: &str = "package q;\nclass User { int f() { return p.Lib.twice(p.Lib.twice(1)); } }";

    fn open(db: &mut VlieDatabase, texts: &[(&str, &str)]) -> Vec<SourceFile> {
        db.set_availability(AvailabilityLevel::FullSemantic);
        let files: Vec<SourceFile> = texts
            .iter()
            .enumerate()
            .map(|(i, (path, text))| {
                let id = FileId::new(i as u32);
                let file = SourceFile::new(
                    db,
                    id,
                    Arc::from(*text),
                    ContentHash::of(text),
                    if path.ends_with(".kt") {
                        Language::Kotlin
                    } else {
                        Language::Java
                    },
                    (*path).into(),
                );
                db.insert_file(id, file);
                file
            })
            .collect();
        let ids: Arc<[FileId]> = files.iter().map(|f| f.file_id(db)).collect();
        let workspace = Workspace::new(db, ids);
        db.set_workspace(workspace);
        files
    }

    fn twice_refs(db: &VlieDatabase, lib: SourceFile) -> Vec<(FileId, TextRange, ReferenceKind)> {
        let offset = TextSize::from(LIB.find("twice").unwrap() as u32);
        let symbol = crate::symbol_at(db, lib, offset).unwrap();
        find_references(db, &symbol, false)
            .into_iter()
            .map(|r| (r.file, r.range, r.kind))
            .collect()
    }

    /// REQ-8775: completion ranks by the project's usage only once the
    /// counts are set; before that, two equal members sort by name.
    #[test]
    fn completion_ranks_by_usage_once_the_counts_are_set() {
        let api = "package p;\npublic class Api { public void alpha() {} public void beta() {} }";
        let user = "package q;\nclass User { void f(p.Api a) { a.beta(); a.beta(); a.beta(); } }";
        let edit = "package q;\nclass Edit { void g(p.Api a) { a. } }";
        let mut db = VlieDatabase::new();
        let files = open(
            &mut db,
            &[
                ("p/Api.java", api),
                ("q/User.java", user),
                ("q/Edit.java", edit),
            ],
        );
        let at = TextSize::from((edit.find("a. ").unwrap() + 2) as u32);
        let labels = |db: &VlieDatabase| -> Vec<SmolStr> {
            crate::completion(db, files[2], at)
                .items
                .into_iter()
                .map(|i| i.label)
                .filter(|l| l == "alpha" || l == "beta")
                .collect()
        };
        assert_eq!(labels(&db), ["alpha", "beta"]);

        let counts = usage_counts(&db);
        assert_eq!(
            counts
                .by_receiver
                .get(&(SmolStr::new("p/Api"), SmolStr::new("p/Api#beta()"))),
            Some(&3)
        );
        let stats = vlie_salsa::CompletionStats::new(&db, Arc::new(counts));
        db.set_completion_stats(stats);
        assert_eq!(labels(&db), ["beta", "alpha"]);
    }

    /// REQ-1380: the index a request reads computes no usage context, which
    /// only the usage list does, in Java and in Kotlin: the class of the
    /// receiver and the one an argument or a typed local expects. Both walks
    /// find the same uses of a symbol named more than once.
    #[test]
    fn only_the_usage_list_computes_contexts() {
        use crate::references::CONTEXT_BODIES;

        let lib = "package p;\npublic class Lib { public static Lib same(Lib v) { return v; } }";
        let java =
            "package q;\nclass User { void f() { p.Lib x = p.Lib.same(p.Lib.same(null)); } }";
        let kotlin = "package q\nfun use() { val x: p.Lib = p.Lib.same(p.Lib.same(p.Lib())) }";
        let mut db = VlieDatabase::new();
        let files = open(
            &mut db,
            &[
                ("p/Lib.java", lib),
                ("q/User.java", java),
                ("q/Use.kt", kotlin),
            ],
        );

        for &file in &files[1..] {
            let before = CONTEXT_BODIES.get();
            let index = crate::references::file_references(&db, file);
            assert_eq!(CONTEXT_BODIES.get(), before);
            let (walked, contexts) = file_references_with_contexts(&db, file);
            assert!(CONTEXT_BODIES.get() > before);
            assert!(*index == walked);
            assert!(contexts.values().any(|c| c.expected.is_some()));

            let listed = file_usages(&db, file);
            let calls: Vec<(Option<&str>, Option<&str>)> = listed
                .usages
                .iter()
                .filter(|u| u.key.starts_with("p/Lib#same("))
                .map(|u| (u.receiver.as_deref(), u.expected.as_deref()))
                .collect();
            assert_eq!(calls, [(Some("p/Lib"), Some("p/Lib")); 2]);
        }
    }

    /// REQ-8775: completion counts the names a project writes, so an operator
    /// that calls a function by convention counts nothing, read from a fresh
    /// usage list or a stored one.
    #[test]
    fn an_operator_counts_as_no_written_name() {
        use vlie_salsa::TestDb;

        let text = "package p\nclass V { operator fun plus(o: V) = o }\n\
                    fun f(a: V) { a + a\n a + a\n a.plus(a) }";
        let count = |db: &VlieDatabase| {
            usage_counts(db)
                .overall
                .iter()
                .find(|(name, _)| name.starts_with("p/V#plus"))
                .map(|(_, count)| *count)
        };
        let (mut db, file) = TestDb::single_kotlin(text);
        db.seal_workspace();
        assert_eq!(count(db.db()), Some(1));

        let dir = tempfile::tempdir().unwrap();
        let store = vlie_store::Store::shared(dir.path()).unwrap();
        let indexes = crate::workspace_indexes();
        vlie_def::persist::persist(db.db(), &store, &[file], &indexes).unwrap();
        vlie_def::persist::load(db.db_mut(), &store, &[file], &indexes);
        assert!(archived(db.db(), file, |_| ()).is_some());
        assert_eq!(count(db.db()), Some(1));
    }

    /// ADR-0452: a warm find references reads stored usages and runs no
    /// inference, matches the cold answer, and after another file's
    /// declaration changes it gives the cold answer for the new text.
    #[test]
    fn warm_find_references_runs_no_inference_and_stays_right() {
        let dir = tempfile::tempdir().unwrap();
        let store = vlie_store::Store::shared(dir.path()).unwrap();
        let indexes = crate::workspace_indexes();
        let texts = [("p/Lib.java", LIB), ("q/User.java", USER)];

        let mut cold = VlieDatabase::new();
        let files = open(&mut cold, &texts);
        let expected = twice_refs(&cold, files[0]);
        assert_eq!(expected.len(), 2);
        vlie_def::persist::persist(&cold, &store, &files, &indexes).unwrap();

        let logs = Arc::new(Mutex::new(None));
        let mut warm = VlieDatabase::with_logs(logs.clone());
        let files = open(&mut warm, &texts);
        vlie_def::persist::load(&mut warm, &store, &files, &indexes);
        *logs.lock() = Some(Vec::new());
        assert_eq!(twice_refs(&warm, files[0]), expected);
        let ran = logs.lock().take().unwrap();
        assert!(
            ran.iter()
                .any(|event| event.contains("closure_fingerprint"))
                && !ran.iter().any(|event| event.contains("file_usages(")),
            "stored references must validate the fingerprint without materializing a usage list: {ran:?}"
        );
        assert!(
            !ran.iter().any(|event| event.contains("inference")),
            "a warm search ran inference: {ran:?}"
        );

        // A closed file's current archive contributes counts without inference.
        *logs.lock() = Some(Vec::new());
        let key = SmolStr::new("p/Lib#twice(I)");
        assert_eq!(
            usage_counts_for(&warm, |_| false).overall.get(&key),
            Some(&2)
        );
        assert!(
            !logs
                .lock()
                .take()
                .unwrap()
                .iter()
                .any(|event| event.contains("full_cst("))
        );

        // A declaration change in another file makes the stored usages
        // stale, so they are resolved again.
        let changed =
            "package q;\nclass User { int f() { return p.Lib.twice(1); } int g() { return 0; } }";
        files[1].set_content(&mut warm).to(Arc::from(changed));
        files[1]
            .set_content_hash(&mut warm)
            .to(ContentHash::of(changed));
        // The stale archive is omitted for closed files, but resolves for an open one.
        *logs.lock() = Some(Vec::new());
        assert_eq!(usage_counts_for(&warm, |_| false).overall.get(&key), None);
        assert!(
            !logs
                .lock()
                .take()
                .unwrap()
                .iter()
                .any(|event| event.contains("full_cst("))
        );
        assert_eq!(
            usage_counts_for(&warm, |file| file == files[1])
                .overall
                .get(&key),
            Some(&1)
        );

        let mut fresh = VlieDatabase::new();
        let fresh_files = open(&mut fresh, &[("p/Lib.java", LIB), ("q/User.java", changed)]);
        assert_eq!(
            twice_refs(&warm, files[0]),
            twice_refs(&fresh, fresh_files[0])
        );
        assert_eq!(twice_refs(&warm, files[0]).len(), 1);
    }

    /// REQ-9930: the stored usages of a file name the function each of its
    /// operators calls, and once the declarations of another file change
    /// they are resolved again, to the function a fresh analysis finds.
    #[test]
    fn stored_operator_references_follow_a_declaration_edit() {
        let library = "package p\ninterface I\nopen class V { operator fun plus(o: V) = o\n\
                       fun plus(o: Int) = this }\nclass W : V(), I";
        let user = "package q\nimport p.*\nfun f(a: V, w: W) { a+w\n a + w }";
        let texts = |library| [("p/V.kt", library), ("q/U.kt", user)];
        let uses = |db: &VlieDatabase, file: SourceFile| {
            let text = file.content(db);
            text.match_indices("plus(")
                .flat_map(|(at, _)| {
                    let at = TextSize::from(at as u32);
                    let symbol = crate::symbol_at(db, file, at).unwrap();
                    find_references(db, &symbol, false)
                        .into_iter()
                        .map(move |r| (at, r.file, r.range, r.kind))
                })
                .collect::<Vec<_>>()
        };
        let dir = tempfile::tempdir().unwrap();
        let store = vlie_store::Store::shared(dir.path()).unwrap();
        let indexes = crate::workspace_indexes();
        let mut cold = VlieDatabase::new();
        let files = open(&mut cold, &texts(library));
        let expected = uses(&cold, files[0]);
        assert_eq!(expected.len(), 2);
        assert!(expected.iter().all(|u| u.3 == ReferenceKind::Operator));
        vlie_def::persist::persist(&cold, &store, &files, &indexes).unwrap();

        let more_specific = library.replace("fun plus(o: Int)", "operator fun plus(o: W)");
        let ambiguous = library.replace("fun plus(o: Int)", "operator fun plus(o: I)");
        let absent = library.replace("operator ", "");
        for (edited, count) in [(&more_specific, 2), (&ambiguous, 0), (&absent, 0)] {
            let mut warm = VlieDatabase::new();
            let files = open(&mut warm, &texts(library));
            vlie_def::persist::load(&mut warm, &store, &files, &indexes);
            assert!(archived(&warm, files[1], |_| ()).is_some());
            assert_eq!(uses(&warm, files[0]), expected);

            files[0]
                .set_content(&mut warm)
                .to(Arc::from(edited.as_str()));
            files[0]
                .set_content_hash(&mut warm)
                .to(ContentHash::of(edited));
            let mut fresh = VlieDatabase::new();
            let fresh_files = open(&mut fresh, &texts(edited));
            let found = uses(&warm, files[0]);
            assert_eq!(found, uses(&fresh, fresh_files[0]), "{edited}");
            assert_eq!(found.len(), count, "{edited}");
            assert_ne!(found, expected, "{edited}");
        }
    }
}
