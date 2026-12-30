// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Text search (SPC-0270): every match of a regular expression
//! across the files a [`SearchScope`] names, answered from a trigram index.
//!
//! Each file's trigram set is a per-file index the workspace store persists.
//! Each module joins its files' sets into postings from a trigram to a
//! roaring bitmap of its files. A search compiles the expression into a query
//! of trigrams that every match satisfies, reads only the files the postings
//! select, and runs the expression on each, so no match comes from the index
//! alone (REQ-7433).

use std::sync::Arc;

use regex_syntax::hir::{Class, Hir, HirKind};
use roaring::RoaringBitmap;
use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use vlie_common::FileId;
use vlie_def::persist::PerFileIndex;
use vlie_def::{SymbolUnit, symbol_units, unit_files};
use vlie_salsa::{Db, SourceFile};
use vlie_store::Table;

use crate::scope::SearchScope;

/// The most exact strings the planner tracks for one part of an expression
/// before it falls back to requiring each part's query.
const MAX_EXACT: usize = 64;

/// The most characters a class may hold for the planner to treat it as its
/// exact strings.
const MAX_CLASS: usize = 16;

/// One file's distinct byte trigrams, ASCII letters folded to lower case,
/// each packed in a `u32`, sorted.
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
pub struct TrigramSet(Box<[u32]>);

impl TrigramSet {
    /// The trigrams of `text`.
    pub fn of(text: &[u8]) -> Self {
        let mut trigrams: Vec<u32> = text.windows(3).map(pack).collect();
        trigrams.sort_unstable();
        trigrams.dedup();
        TrigramSet(trigrams.into())
    }

    /// The trigrams, sorted.
    pub fn trigrams(&self) -> &[u32] {
        &self.0
    }
}

/// Three bytes, ASCII letters folded to lower case, as one `u32`.
fn pack(window: &[u8]) -> u32 {
    let byte = |i: usize| u32::from(window[i].to_ascii_lowercase());
    (byte(0) << 16) | (byte(1) << 8) | byte(2)
}

/// The trigram set of `file`: the stored one while the file's content is
/// unchanged, and else one built from its text.
#[salsa::tracked(returns(clone))]
pub fn file_trigrams(db: &dyn Db, file: SourceFile) -> Arc<TrigramSet> {
    if let Some(set) = vlie_def::persist::stored::<TrigramIndex>(db, file) {
        return set;
    }
    Arc::new(TrigramSet::of(file.content(db).as_bytes()))
}

/// The trigram set as a per-file index in the workspace store.
pub struct TrigramIndex;

impl PerFileIndex for TrigramIndex {
    const TABLE: Table = Table::Trigrams;
    const FORMAT_VERSION: u32 = 2;
    type Value = TrigramSet;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<TrigramSet> {
        file_trigrams(db, file)
    }
}

/// One module's postings: each trigram to the bitmap of the positions, in
/// `unit_files`, of the files that hold it.
#[derive(Debug, Default, PartialEq)]
struct UnitTrigrams {
    postings: FxHashMap<u32, RoaringBitmap>,
}

/// The postings of one module, rebuilt from its files' trigram sets, so an
/// edit rebuilds only its own module's (REQ-8357).
#[salsa::tracked(returns(clone))]
fn unit_trigrams<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> Arc<UnitTrigrams> {
    let mut postings: FxHashMap<u32, RoaringBitmap> = FxHashMap::default();
    for (position, &file) in unit_files(db, unit).iter().enumerate() {
        db.unwind_if_revision_cancelled();
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        let mut add = |trigram| {
            postings.entry(trigram).or_default().insert(position as u32);
        };
        if vlie_def::persist::with_archived::<TrigramIndex, _>(db, source, |set| {
            for value in set.0.iter() {
                add(value.to_native());
            }
        })
        .is_none()
        {
            for &value in file_trigrams(db, source).trigrams() {
                add(value);
            }
        }
    }
    Arc::new(UnitTrigrams { postings })
}

/// What every match of an expression satisfies, in trigrams.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Query {
    /// Nothing: any file can match.
    All,
    /// The file holds this trigram.
    Trigram(u32),
    /// The file satisfies every part.
    And(Vec<Query>),
    /// The file satisfies one part.
    Or(Vec<Query>),
}

impl Query {
    fn and(parts: Vec<Query>) -> Query {
        let mut kept: Vec<Query> = Vec::new();
        for part in parts {
            match part {
                Query::All => {}
                Query::And(inner) => kept.extend(inner),
                other => kept.push(other),
            }
        }
        kept.dedup();
        match kept.len() {
            0 => Query::All,
            1 => kept.remove(0),
            _ => Query::And(kept),
        }
    }

    fn or(parts: Vec<Query>) -> Query {
        let mut kept: Vec<Query> = Vec::new();
        for part in parts {
            match part {
                Query::All => return Query::All,
                Query::Or(inner) => kept.extend(inner),
                other => kept.push(other),
            }
        }
        kept.dedup();
        match kept.len() {
            0 => Query::All,
            1 => kept.remove(0),
            _ => Query::Or(kept),
        }
    }

    /// The positions of the module's files that satisfy the query, or
    /// `None` when every file does.
    fn eval(&self, postings: &UnitTrigrams) -> Option<RoaringBitmap> {
        match self {
            Query::All => None,
            Query::Trigram(t) => Some(postings.postings.get(t).cloned().unwrap_or_default()),
            Query::And(parts) => {
                let mut result: Option<RoaringBitmap> = None;
                for part in parts {
                    if let Some(bits) = part.eval(postings) {
                        let next = match result {
                            Some(acc) => acc & bits,
                            None => bits,
                        };
                        if next.is_empty() {
                            return Some(next);
                        }
                        result = Some(next);
                    }
                }
                result
            }
            Query::Or(parts) => {
                let mut result = RoaringBitmap::new();
                for part in parts {
                    result |= part.eval(postings)?;
                }
                Some(result)
            }
        }
    }
}

/// What the planner knows about one part of an expression: the strings it
/// matches exactly, folded, when there are few enough, else a query every
/// match of it satisfies.
struct Info {
    exact: Option<Vec<Vec<u8>>>,
    query: Query,
}

impl Info {
    fn exact(strings: Vec<Vec<u8>>) -> Info {
        let mut strings: Vec<Vec<u8>> = strings
            .into_iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();
        strings.sort();
        strings.dedup();
        Info {
            exact: Some(strings),
            query: Query::All,
        }
    }

    fn query(query: Query) -> Info {
        Info { exact: None, query }
    }

    /// The query this part requires: each exact string's trigrams, one
    /// alternative per string, or the part's own query.
    fn into_query(self) -> Query {
        let Some(strings) = self.exact else {
            return self.query;
        };
        Query::or(
            strings
                .iter()
                .map(|s| {
                    if s.len() < 3 {
                        return Query::All;
                    }
                    Query::and(s.windows(3).map(|w| Query::Trigram(pack(w))).collect())
                })
                .collect(),
        )
    }
}

/// The query every match of `hir` satisfies.
fn plan(hir: &Hir) -> Query {
    analyze(hir).into_query()
}

fn analyze(hir: &Hir) -> Info {
    match hir.kind() {
        HirKind::Empty | HirKind::Look(_) => Info::exact(vec![Vec::new()]),
        HirKind::Literal(literal) => Info::exact(vec![literal.0.to_vec()]),
        HirKind::Class(class) => class_info(class),
        HirKind::Capture(capture) => analyze(&capture.sub),
        HirKind::Repetition(repetition) => {
            if repetition.min == 0 {
                return Info::query(Query::All);
            }
            let sub = analyze(&repetition.sub);
            if repetition.min == 1 && repetition.max == Some(1) {
                sub
            } else {
                Info::query(sub.into_query())
            }
        }
        HirKind::Concat(parts) => {
            let mut acc = Info::exact(vec![Vec::new()]);
            for part in parts {
                acc = concat(acc, analyze(part));
            }
            acc
        }
        HirKind::Alternation(branches) => {
            let infos: Vec<Info> = branches.iter().map(analyze).collect();
            let total: usize = infos
                .iter()
                .map(|i| i.exact.as_ref().map_or(usize::MAX, Vec::len))
                .fold(0, usize::saturating_add);
            if total <= MAX_EXACT {
                let strings = infos.into_iter().flat_map(|i| i.exact.unwrap_or_default());
                Info::exact(strings.collect())
            } else {
                Info::query(Query::or(infos.into_iter().map(Info::into_query).collect()))
            }
        }
    }
}

/// `left` followed by `right`: their exact strings joined while there are
/// few enough, else both parts' queries.
fn concat(left: Info, right: Info) -> Info {
    if let (Some(a), Some(b)) = (&left.exact, &right.exact)
        && a.len().saturating_mul(b.len()) <= MAX_EXACT
    {
        let joined = a
            .iter()
            .flat_map(|x| b.iter().map(move |y| [x.as_slice(), y.as_slice()].concat()))
            .collect();
        return Info::exact(joined);
    }
    Info::query(Query::and(vec![left.into_query(), right.into_query()]))
}

/// A class of at most [`MAX_CLASS`] characters as its exact strings, and a
/// larger one as requiring nothing.
fn class_info(class: &Class) -> Info {
    let mut strings: Vec<Vec<u8>> = Vec::new();
    match class {
        Class::Unicode(unicode) => {
            for range in unicode.ranges() {
                for c in range.start()..=range.end() {
                    if strings.len() >= MAX_CLASS {
                        return Info::query(Query::All);
                    }
                    strings.push(c.to_string().into_bytes());
                }
            }
        }
        Class::Bytes(bytes) => {
            for range in bytes.ranges() {
                for b in range.start()..=range.end() {
                    if strings.len() >= MAX_CLASS {
                        return Info::query(Query::All);
                    }
                    strings.push(vec![b]);
                }
            }
        }
    }
    Info::exact(strings)
}

/// One match of a text search.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextMatch {
    /// The file that holds it.
    pub file: FileId,
    /// The matched bytes.
    pub range: TextRange,
}

/// One match of a text search in the sources attached to a classpath
/// archive, which [`SearchScope::WorkspaceAndDeps`] reads.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LibraryTextMatch {
    /// The library document that holds it, as
    /// [`crate::library::LibraryDocument::path`] names it and
    /// [`crate::library::library_document_at`] reads it back.
    pub document: String,
    /// The matched bytes.
    pub range: TextRange,
}

/// The answer to a text search.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextSearch {
    /// Every workspace match, in workspace file order and then source
    /// order.
    pub matches: Vec<TextMatch>,
    /// Every match in the dependencies' attached sources, after the
    /// workspace's, in classpath order.
    pub library_matches: Vec<LibraryTextMatch>,
    /// How many files the search read, which the trigrams selected.
    pub files_read: usize,
}

impl TextSearch {
    /// How many matches the search found, the workspace's and the
    /// libraries'.
    pub fn len(&self) -> usize {
        self.matches.len() + self.library_matches.len()
    }

    /// Whether the search found no match.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Why a text search couldn't run.
#[derive(Debug, thiserror::Error)]
pub enum TextSearchError {
    /// The pattern isn't a regular expression.
    #[error("invalid regular expression: {0}")]
    Pattern(String),
}

/// Every match of `pattern` across the files `scope` names, at most `limit`
/// of them (SPC-0270): the workspace's files the trigram index selects, or
/// those under a source root, and for [`SearchScope::WorkspaceAndDeps`]
/// then the sources the classpath's archives carry.
///
/// # Errors
///
/// Returns [`TextSearchError::Pattern`] when `pattern` doesn't parse, before
/// any file is read.
pub fn text_search(
    db: &dyn Db,
    pattern: &str,
    limit: usize,
    scope: &SearchScope,
) -> Result<TextSearch, TextSearchError> {
    let hir = regex_syntax::Parser::new()
        .parse(pattern)
        .map_err(|e| TextSearchError::Pattern(e.to_string()))?;
    let regex = regex::Regex::new(pattern).map_err(|e| TextSearchError::Pattern(e.to_string()))?;
    if limit == 0 {
        return Ok(TextSearch::default());
    }
    let query = plan(&hir);
    let in_scope = scope.files(db);

    let mut selected: FxHashSet<FileId> = FxHashSet::default();
    for &unit in symbol_units(db).iter() {
        let files = unit_files(db, unit);
        if in_scope
            .as_ref()
            .is_some_and(|keep| !files.iter().any(|file| keep.contains(file)))
        {
            continue;
        }
        match query.eval(&unit_trigrams(db, unit)) {
            None => selected.extend(files.iter().copied()),
            Some(bits) => selected.extend(bits.iter().map(|p| files[p as usize])),
        }
    }
    if let Some(keep) = &in_scope {
        selected.retain(|file| keep.contains(file));
    }

    let mut search = TextSearch::default();
    // Two views of one file share its path, so a match is reported once.
    let mut seen: FxHashSet<(smol_str::SmolStr, TextRange)> = FxHashSet::default();
    let files = db
        .workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default();
    for file in files.into_iter().filter(|f| selected.contains(f)) {
        db.unwind_if_revision_cancelled();
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        search.files_read += 1;
        let text = source.content(db);
        for found in regex.find_iter(text) {
            let Some(range) = text_range(found.start(), found.end()) else {
                continue;
            };
            if !seen.insert((source.path(db).clone(), range)) {
                continue;
            }
            search.matches.push(TextMatch { file, range });
            if search.len() >= limit {
                return Ok(search);
            }
        }
    }
    if scope.includes_dependencies() {
        search_library_sources(db, &regex, limit, &mut search);
    }
    Ok(search)
}

/// Byte offsets of whole-word literal matches, using identifier characters
/// as word constituents. Used when a refactoring already knows its files.
pub(crate) fn whole_word_matches<'a>(
    text: &'a str,
    word: &'a str,
) -> impl Iterator<Item = (usize, &'a str)> + 'a {
    let constituent = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    text.match_indices(word).filter(move |(start, matched)| {
        !text[..*start].chars().next_back().is_some_and(constituent)
            && !text[*start + matched.len()..]
                .chars()
                .next()
                .is_some_and(constituent)
    })
}

/// The range of a match's byte offsets, or `None` for a file past 4 GiB,
/// which no range of the database can address.
fn text_range(start: usize, end: usize) -> Option<TextRange> {
    let start = u32::try_from(start).ok()?;
    let end = u32::try_from(end).ok()?;
    Some(TextRange::new(start.into(), end.into()))
}

/// Add `regex`'s matches in the source archives the classpath's archives
/// carry to `search`, until it holds `limit` matches. Each `.java` or `.kt`
/// entry is the document of the top-level class it is named for, so a match
/// names that document. A JDK's platform archive is read through its
/// `src.zip` as a library document is.
fn search_library_sources(
    db: &dyn Db,
    regex: &regex::Regex,
    limit: usize,
    search: &mut TextSearch,
) {
    let Some(classpath) = db.classpath() else {
        return;
    };
    // Multiple classpath views (such as release views of a multi-release
    // archive, `ct.sym`, or Kotlin source sets) can share one source archive.
    // Group views by `(sources, layout)` so each archive entry is read once
    // while entries exclusive to later views keep their owning view's prefix.
    struct SourceArchiveGroup {
        sources: std::path::PathBuf,
        layout: crate::library::SourceLayout,
        views: Vec<(smol_str::SmolStr, Arc<vlie_stubs::JarClassIndex>)>,
    }
    let mut groups: Vec<SourceArchiveGroup> = Vec::new();
    let mut by_archive: FxHashMap<(std::path::PathBuf, crate::library::SourceLayout), usize> =
        FxHashMap::default();
    for (jar_index, entry) in classpath.jars(db).iter().enumerate() {
        db.unwind_if_revision_cancelled();
        let Some((sources, layout)) = crate::library::attached_sources(entry) else {
            continue;
        };
        let Ok(jar_index) = u32::try_from(jar_index) else {
            continue;
        };
        let Some(archive) = crate::library::archive_hex(db, jar_index) else {
            continue;
        };
        let classes = vlie_stubs::jar_class_index(db, entry.jar_id(db));
        let group = match by_archive.get(&(sources.clone(), layout)).copied() {
            Some(index) => &mut groups[index],
            None => {
                let index = groups.len();
                by_archive.insert((sources.clone(), layout), index);
                groups.push(SourceArchiveGroup {
                    sources,
                    layout,
                    views: Vec::new(),
                });
                &mut groups[index]
            }
        };
        group.views.push((archive, classes));
    }
    for group in groups {
        db.unwind_if_revision_cancelled();
        let Ok(file) = std::fs::File::open(&group.sources) else {
            continue;
        };
        let Ok(mut zip) = zip::ZipArchive::new(file) else {
            continue;
        };
        for index in 0..zip.len() {
            db.unwind_if_revision_cancelled();
            let Ok(mut source) = zip.by_index(index) else {
                continue;
            };
            let Ok(name) = source.name().map(|name| name.into_owned()) else {
                continue;
            };
            let binary = match group.layout {
                crate::library::SourceLayout::Packages => Some(name.as_str()),
                crate::library::SourceLayout::Modules => name.split_once('/').map(|(_, rest)| rest),
            };
            let Some(binary) = binary else {
                continue;
            };
            let Some((binary, extension)) = binary
                .strip_suffix(".java")
                .map(|b| (b, "java"))
                .or_else(|| binary.strip_suffix(".kt").map(|b| (b, "kt")))
            else {
                continue;
            };
            let Some(document) = group.views.iter().find_map(|(archive, classes)| {
                let candidate = format!("{archive}/{binary}.{extension}");
                let (_, dotted) = crate::library::parse_document_path(&candidate)?;
                classes.class_path_for(&dotted).map(|_| candidate)
            }) else {
                continue;
            };
            let mut text = String::new();
            if std::io::Read::read_to_string(&mut source, &mut text).is_err() {
                continue;
            }
            search.files_read += 1;
            for found in regex.find_iter(&text) {
                let Some(range) = text_range(found.start(), found.end()) else {
                    continue;
                };
                search.library_matches.push(LibraryTextMatch {
                    document: document.clone(),
                    range,
                });
                if search.len() >= limit {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    fn query(pattern: &str) -> Query {
        plan(&regex_syntax::Parser::new().parse(pattern).unwrap())
    }

    fn t(s: &str) -> Query {
        Query::Trigram(pack(s.as_bytes()))
    }

    #[test]
    fn a_literal_requires_each_of_its_trigrams() {
        assert_eq!(
            query("Clock"),
            Query::And(vec![t("clo"), t("loc"), t("ock")])
        );
    }

    #[test]
    fn an_alternation_requires_one_branch() {
        assert_eq!(
            query("abcd|wxyz"),
            Query::Or(vec![
                Query::And(vec![t("abc"), t("bcd")]),
                Query::And(vec![t("wxy"), t("xyz")]),
            ])
        );
    }

    #[test]
    fn an_optional_part_or_a_short_literal_requires_nothing() {
        assert_eq!(query("ab"), Query::All);
        assert_eq!(query("(abc)?"), Query::All);
        assert_eq!(query(".*"), Query::All);
        assert_eq!(query("abc|x"), Query::All);
    }

    /// ASCII case folds to the index's lower case, so `(?i)` still narrows
    /// the files; Unicode's extra case forms, such as the Kelvin sign for
    /// `k`, add alternatives rather than dropping the constraint.
    #[test]
    fn a_case_insensitive_literal_still_requires_trigrams() {
        assert_eq!(query("(?i)clue"), query("clue"));
        let folded = query("(?i)clock");
        assert_ne!(folded, Query::All);
        let Query::Or(alternatives) = folded else {
            panic!("expected one alternative per case form of k");
        };
        assert!(alternatives.contains(&query("clock")));
    }

    #[test]
    fn a_wildcard_between_literals_requires_both() {
        assert_eq!(query("abc.*xyz"), Query::And(vec![t("abc"), t("xyz")]));
    }

    /// SPC-0270: a search returns exactly what a scan of every file finds,
    /// and reads only the files its trigrams select.
    #[test]
    fn a_search_equals_a_scan_and_reads_only_selected_files() {
        let texts = [
            "class Clock { int tick() { return 1; } }",
            "class Timer { Clock clock; }",
            "class Other { int unrelated; }",
            "class Third { String label = \"tock\"; }",
        ];
        let mut db = TestDb::new();
        let ids: Vec<FileId> = texts.iter().map(|t| db.add_java(t).1).collect();
        db.seal_workspace();

        for pattern in [
            "Clock",
            "(?i)clock",
            "t[io]ck",
            "class \\w+ \\{",
            "nothing here",
        ] {
            let regex = regex::Regex::new(pattern).unwrap();
            let scanned: Vec<TextMatch> = ids
                .iter()
                .zip(texts)
                .flat_map(|(&file, text)| {
                    regex.find_iter(text).map(move |m| TextMatch {
                        file,
                        range: TextRange::new((m.start() as u32).into(), (m.end() as u32).into()),
                    })
                })
                .collect();
            let search =
                text_search(db.db(), pattern, usize::MAX, &SearchScope::Workspace).unwrap();
            assert_eq!(search.matches, scanned, "pattern {pattern}");
            let holding: FxHashSet<FileId> = scanned.iter().map(|m| m.file).collect();
            assert!(search.files_read >= holding.len());
            if pattern == "Clock" {
                assert_eq!(search.files_read, 2, "only the two files that spell it");
            }
            if pattern == "nothing here" {
                assert_eq!(search.files_read, 0);
            }
        }
    }

    /// A source root scope reads only the files under it, and the
    /// dependency scope adds nothing where the classpath carries no
    /// sources.
    #[test]
    fn a_scope_selects_the_files_searched() {
        let mut db = TestDb::new();
        let (_, core) = db.add_file_at(
            "/w/core/src/A.java",
            "class A { Clock c; }",
            vlie_salsa::Language::Java,
        );
        db.add_file_at(
            "/w/app/src/B.java",
            "class B { Clock c; }",
            vlie_salsa::Language::Java,
        );
        db.seal_workspace();
        let all = text_search(db.db(), "Clock", 10, &SearchScope::Workspace).unwrap();
        assert_eq!(all.matches.len(), 2);
        let root = SearchScope::SourceRoot(std::path::PathBuf::from("/w/core/src"));
        let scoped = text_search(db.db(), "Clock", 10, &root).unwrap();
        assert_eq!(
            scoped.matches.iter().map(|m| m.file).collect::<Vec<_>>(),
            [core]
        );
        assert_eq!(scoped.files_read, 1);
        let deps = text_search(db.db(), "Clock", 10, &SearchScope::WorkspaceAndDeps).unwrap();
        assert_eq!(deps, all);
        let one = text_search(db.db(), "Clock", 1, &SearchScope::WorkspaceAndDeps).unwrap();
        assert_eq!(one.len(), 1);
    }

    /// The sources a classpath archive carries are searched after the
    /// workspace, each match naming its class's library document.
    #[test]
    fn the_dependency_scope_searches_attached_sources() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("lib.jar");
        let sources = dir.path().join("lib-sources.jar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&sources).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for path in ["module-info.java", "api/Unknown.kt", "../Invalid.java"] {
            zip.start_file(path, options).unwrap();
            zip.write_all(b"Clock").unwrap();
        }
        zip.start_file("api/Api.java", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"package api;\npublic class Api { /* Clock */ }\n")
            .unwrap();
        zip.finish().unwrap();
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        zip.start_file("api/Api.class", options).unwrap();
        zip.write_all(include_bytes!(
            "../../vlie-stubs/tests/fixtures/modules/classes-only/api/Api.class"
        ))
        .unwrap();
        zip.finish().unwrap();
        let mut db = TestDb::new();
        db.add_java("class A { Clock c; }");
        db.seal_workspace();
        let entry = vlie_salsa::JarEntry::new(jar, [0xab; 16]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
        db.db_mut().set_classpath(classpath);
        let found = text_search(db.db(), "Clock", 2, &SearchScope::WorkspaceAndDeps).unwrap();
        assert_eq!(found.matches.len(), 1);
        let archive = "ab".repeat(16);
        assert_eq!(
            found.library_matches,
            [LibraryTextMatch {
                document: format!("{archive}/api/Api.java"),
                range: TextRange::new(35.into(), 40.into()),
            }]
        );
        let hit = &found.library_matches[0];
        let doc = crate::library::library_document_at(db.db(), &hit.document).unwrap();
        assert_eq!(&doc.text[hit.range], "Clock");
        let workspace = text_search(db.db(), "Clock", 10, &SearchScope::Workspace).unwrap();
        assert!(workspace.library_matches.is_empty());
    }

    #[test]
    fn a_zero_limit_validates_the_pattern_without_reading_files() {
        let mut db = TestDb::new();
        db.add_java("class Clock {}");
        db.seal_workspace();
        let scope = SearchScope::WorkspaceAndDeps;
        let found = text_search(db.db(), "Clock", 0, &scope).unwrap();
        assert!(found.is_empty());
        assert_eq!(found.files_read, 0);
        assert!(matches!(
            text_search(db.db(), "(", 0, &scope),
            Err(TextSearchError::Pattern(_))
        ));
    }

    #[test]
    fn an_invalid_pattern_reads_no_file() {
        let (db, _) = TestDb::single_java("class A {}");
        assert!(matches!(
            text_search(db.db(), "(unclosed", 10, &SearchScope::Workspace),
            Err(TextSearchError::Pattern(_))
        ));
    }

    #[test]
    fn release_scoped_library_source_match_keeps_release_in_document_path() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("lib.jar");
        let sources = dir.path().join("lib-sources.jar");
        let options = zip::write::SimpleFileOptions::default();
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&sources).unwrap());
        zip.start_file("api/Api.java", options).unwrap();
        zip.write_all(b"package api;\npublic class Api { /* Clock */ }\n")
            .unwrap();
        zip.finish().unwrap();
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        zip.start_file("api/Api.class", options).unwrap();
        zip.write_all(include_bytes!(
            "../../vlie-stubs/tests/fixtures/modules/classes-only/api/Api.class"
        ))
        .unwrap();
        zip.finish().unwrap();

        let mut db = TestDb::new();
        db.add_java("class A {}");
        db.seal_workspace();
        let entry = vlie_salsa::JarEntry::at_release(jar, [0xcd; 16], 17);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
        db.db_mut().set_classpath(classpath);
        let found = text_search(db.db(), "Clock", 2, &SearchScope::WorkspaceAndDeps).unwrap();
        assert_eq!(found.library_matches.len(), 1);
        let hit = &found.library_matches[0];
        let expected_prefix = format!("{}-17/", "cd".repeat(16));
        assert!(
            hit.document.starts_with(&expected_prefix),
            "expected release suffix in document path: {}",
            hit.document
        );
        let doc = crate::library::library_document_at(db.db(), &hit.document).unwrap();
        assert_eq!(&doc.text[hit.range], "Clock");
    }

    #[test]
    fn shared_source_zip_with_disjoint_classpath_views_preserves_both_prefixes() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let sources = dir.path().join("shared-sources.jar");
        let jar11 = dir.path().join("lib-11.jar");
        let jar17 = dir.path().join("lib-17.jar");
        let options = zip::write::SimpleFileOptions::default();

        let mut src_zip = zip::ZipWriter::new(std::fs::File::create(&sources).unwrap());
        src_zip.start_file("p/Early.java", options).unwrap();
        src_zip
            .write_all(b"package p;\npublic abstract class Early { /* Needle */ }\n")
            .unwrap();
        src_zip.start_file("p/Late.java", options).unwrap();
        src_zip
            .write_all(b"package p;\npublic abstract class Late { /* Needle */ }\n")
            .unwrap();
        src_zip.finish().unwrap();

        let mut zip11 = zip::ZipWriter::new(std::fs::File::create(&jar11).unwrap());
        zip11.start_file("p/Early.class", options).unwrap();
        zip11
            .write_all(&crate::library_jar::abstract_class(
                "p/Early",
                "Early.java",
                &[],
            ))
            .unwrap();
        zip11.finish().unwrap();

        let mut zip17 = zip::ZipWriter::new(std::fs::File::create(&jar17).unwrap());
        zip17.start_file("p/Late.class", options).unwrap();
        zip17
            .write_all(&crate::library_jar::abstract_class(
                "p/Late",
                "Late.java",
                &[],
            ))
            .unwrap();
        zip17.finish().unwrap();

        let mut db = TestDb::new();
        db.add_java("class A {}");
        db.seal_workspace();
        let mut entry11 = vlie_salsa::JarEntry::at_release(jar11, [0x11; 16], 11);
        entry11.sources = Some(sources.clone());
        let mut entry17 = vlie_salsa::JarEntry::at_release(jar17, [0x17; 16], 17);
        entry17.sources = Some(sources);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry11, entry17].into());
        db.db_mut().set_classpath(classpath);

        let found = text_search(db.db(), "Needle", 10, &SearchScope::WorkspaceAndDeps).unwrap();
        assert_eq!(found.files_read, 2);
        let docs: Vec<&str> = found
            .library_matches
            .iter()
            .map(|hit| hit.document.as_str())
            .collect();
        let early = format!("{}-11/p/Early.java", "11".repeat(16));
        let late = format!("{}-17/p/Late.java", "17".repeat(16));
        assert!(docs.contains(&early.as_str()), "{docs:?}");
        assert!(docs.contains(&late.as_str()), "{docs:?}");
        for hit in &found.library_matches {
            let doc = crate::library::library_document_at(db.db(), &hit.document).unwrap();
            assert_eq!(&doc.text[hit.range], "Needle");
        }
    }
}
