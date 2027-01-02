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
//! alone (SPC-0270).

use std::sync::Arc;

use regex_syntax::hir::{Class, Hir, HirKind};
use roaring::RoaringBitmap;
use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize};
use vlie_core::FileId;
use vlie_item_tree::persist::PerFileIndex;
use vlie_item_tree::{SymbolUnit, symbol_units, unit_files};
use vlie_salsa::{Db, SourceFile};
use vlie_store::Table;

use vlie_ide_declaration_rendering::library::{LibrarySourceReader, source_archives};
use vlie_ide_symbol_queries::scope::SearchScope;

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
    if let Some(set) = vlie_item_tree::persist::stored::<TrigramIndex>(db, file) {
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
        if vlie_item_tree::persist::with_archived::<TrigramIndex, _>(db, source, |set| {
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
    /// [`vlie_ide_declaration_rendering::library::LibraryDocument::path`] names it and
    /// [`vlie_ide_declaration_rendering::library::library_document_at`] reads it back.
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
/// then the sources the classpath's archives carry, opened through `reader`.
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
    reader: &dyn LibrarySourceReader,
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
        db.unwind_if_revision_cancelled();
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
    // Two views of one file share its path and text, so one is read.
    let mut seen: FxHashSet<&str> = FxHashSet::default();
    let files = db
        .workspace()
        .map(|w| w.files(db).to_vec())
        .unwrap_or_default();
    for file in files.into_iter().filter(|f| selected.contains(f)) {
        db.unwind_if_revision_cancelled();
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        if !seen.insert(source.path(db)) {
            continue;
        }
        search.files_read += 1;
        let text = source.content(db);
        for found in regex.find_iter(text) {
            let Some(range) = text_range(found.start(), found.end()) else {
                continue;
            };
            search.matches.push(TextMatch { file, range });
            if search.len() >= limit {
                return Ok(search);
            }
        }
    }
    if scope.includes_dependencies() {
        search_library_sources(db, &regex, limit, &mut search, reader);
    }
    Ok(search)
}

/// Byte offsets of whole-word literal matches, using identifier characters
/// as word constituents. Used when a refactoring already knows its files.
pub fn whole_word_matches<'a>(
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
/// carry to `search`, until it holds `limit` matches. Each names the document
/// that shows the matched file, whose offsets are the match's.
fn search_library_sources(
    db: &dyn Db,
    regex: &regex::Regex,
    limit: usize,
    search: &mut TextSearch,
    reader: &dyn LibrarySourceReader,
) {
    for archive in source_archives(db, reader) {
        db.unwind_if_revision_cancelled();
        let Some(mut sources) = archive.open(reader) else {
            continue;
        };
        for index in 0..sources.len() {
            db.unwind_if_revision_cancelled();
            let Some(source) = sources.read(index) else {
                continue;
            };
            search.files_read += 1;
            let mut found = regex
                .find_iter(source.text())
                .filter_map(|found| text_range(found.start(), found.end()))
                .peekable();
            if found.peek().is_none() {
                continue;
            }
            let Some(document) = archive.document_of(db, &mut sources, &source) else {
                continue;
            };
            for range in found {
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
