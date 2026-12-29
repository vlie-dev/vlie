// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The declaration index behind `workspace/symbol` (SPC-0270).
//!
//! Each file's declarations come from its outline, the same one document
//! symbols show. Each module's declarations form one immutable FST from the
//! lowercased name to the declarations with that name, so an edit rebuilds
//! only its own module's FST, and Salsa keeps every other module's because
//! their inputs didn't change. A query composes a subsequence automaton,
//! which matches exact, prefix, camel-case and subsequence queries, with a
//! Levenshtein automaton of distance 2 for typos, over the union of the
//! modules' FSTs, and ranks what matches (REQ-8600, REQ-1316).

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::Arc;

use fst::automaton::{Levenshtein, Subsequence};
use fst::{Automaton, IntoStreamer, Map, MapBuilder, Streamer};
use rowan::TextRange;
use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};
use smol_str::{SmolStr, format_smolstr};
use vlie_common::FileId;
use vlie_def::persist::PerFileIndex;
use vlie_def::{SymbolUnit, symbol_units, unit_files};
use vlie_salsa::{Db, SourceFile};
use vlie_store::Table;
use vlie_stubs::{LibrarySymbolEntry, LibrarySymbolIndex, LibrarySymbolKind};

use crate::scope::SearchScope;
use crate::structure::{Symbol, SymbolKind, document_symbols};

/// One declaration the index holds.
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
pub struct FileSymbol {
    /// The declared name.
    pub name: SmolStr,
    /// The names of the declarations around it, dotted.
    pub container: SmolStr,
    /// What it declares.
    pub kind: SymbolKind,
    /// The file that declares it.
    #[rkyv(with = vlie_store::rkyv_with::Coordinate)]
    pub file: FileId,
    /// The whole declaration.
    #[serde(with = "stored_range")]
    #[rkyv(with = vlie_store::rkyv_with::Coordinate)]
    pub range: TextRange,
    /// The declared name inside it.
    #[serde(with = "stored_range")]
    #[rkyv(with = vlie_store::rkyv_with::Coordinate)]
    pub selection_range: TextRange,
    /// Whether it is annotated `@Deprecated`.
    pub deprecated: bool,
}

/// A range in the store, as its two offsets, refused when the start comes
/// after the end, because a stored value is read across a trust boundary.
pub(crate) mod stored_range {
    use rowan::TextRange;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(crate) fn serialize<S: Serializer>(range: &TextRange, s: S) -> Result<S::Ok, S::Error> {
        (u32::from(range.start()), u32::from(range.end())).serialize(s)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<TextRange, D::Error> {
        let (start, end) = <(u32, u32)>::deserialize(d)?;
        if start > end {
            return Err(serde::de::Error::custom("range starts after its end"));
        }
        Ok(TextRange::new(start.into(), end.into()))
    }
}

/// The declarations of one file, flattened from its outline.
#[derive(
    Clone,
    Debug,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct FileSymbols(Box<[FileSymbol]>);

impl std::ops::Deref for FileSymbols {
    type Target = [FileSymbol];

    fn deref(&self) -> &[FileSymbol] {
        &self.0
    }
}

/// The outline symbols as a per-file index in the workspace store.
pub struct OutlineIndex;

impl PerFileIndex for OutlineIndex {
    const TABLE: Table = Table::Symbols;
    const FORMAT_VERSION: u32 = 2;
    type Value = FileSymbols;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<FileSymbols> {
        file_symbols(db, file)
    }

    fn adopt(symbols: &mut FileSymbols, db: &dyn Db, file: SourceFile) {
        let id = file.file_id(db);
        for symbol in symbols.0.iter_mut() {
            symbol.file = id;
        }
    }
}

/// Every declaration `file` makes, flattened from its outline: the stored
/// list while the file's content is unchanged, so a warm start parses no
/// closed file for it. A constructor is left out, since its class already
/// names it.
#[salsa::tracked(returns(clone))]
pub fn file_symbols(db: &dyn Db, file: SourceFile) -> Arc<FileSymbols> {
    if let Some(symbols) = vlie_def::persist::stored::<OutlineIndex>(db, file) {
        return symbols;
    }
    let package = crate::navigation::file_package(db, file);
    let file_id = file.file_id(db);
    let mut out = Vec::new();
    let mut stack: Vec<(Symbol, SmolStr)> = document_symbols(
        db,
        &crate::document::SyntaxDocument::File(file),
    )
    .into_iter()
    .rev()
    .map(|symbol| (symbol, package.clone()))
    .collect();
    while let Some((symbol, container)) = stack.pop() {
        let Symbol {
            name,
            kind,
            range,
            selection_range,
            deprecated,
            children,
        } = symbol;
        let inner = (!children.is_empty()).then(|| {
            if container.is_empty() {
                name.clone()
            } else {
                format_smolstr!("{container}.{name}")
            }
        });
        if kind != SymbolKind::Constructor {
            out.push(FileSymbol {
                name,
                container,
                kind,
                file: file_id,
                range,
                selection_range,
                deprecated,
            });
        }
        if let Some(inner) = inner {
            for child in children.into_iter().rev() {
                stack.push((child, inner.clone()));
            }
        }
    }
    Arc::new(FileSymbols(out.into()))
}

/// One module's declarations, sorted by lowercased name, with the FST that
/// maps each lowercased name to the run of declarations it names.
pub struct UnitIndex {
    map: Map<Vec<u8>>,
    symbols: Box<[(FileId, usize)]>,
}

impl PartialEq for UnitIndex {
    fn eq(&self, other: &Self) -> bool {
        self.symbols == other.symbols
            && self.map.as_fst().as_bytes() == other.map.as_fst().as_bytes()
    }
}

impl Eq for UnitIndex {}

impl std::fmt::Debug for UnitIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnitIndex")
            .field("symbols", &self.symbols.len())
            .finish_non_exhaustive()
    }
}

/// The FST of one module. It reads only its own files' declarations, so an
/// edit in another module leaves it as it was (REQ-8357, REQ-8601).
#[salsa::tracked(returns(clone))]
pub fn unit_index<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> Arc<UnitIndex> {
    #[cfg(test)]
    tests::REBUILT.with(|r| r.borrow_mut().push(unit.module(db).clone()));
    let mut symbols = Vec::new();
    for &file in unit_files(db, unit).iter() {
        db.unwind_if_revision_cancelled();
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        if vlie_def::persist::with_archived::<OutlineIndex, _>(db, source, |outline| {
            symbols.extend(
                outline
                    .0
                    .iter()
                    .enumerate()
                    .map(|(i, s)| (s.name.to_lowercase(), file, i)),
            );
        })
        .is_none()
        {
            symbols.extend(
                file_symbols(db, source)
                    .iter()
                    .enumerate()
                    .map(|(i, s)| (s.name.to_lowercase(), file, i)),
            );
        }
    }
    symbols.sort_unstable();
    let mut builder = MapBuilder::memory();
    let mut start = 0;
    while start < symbols.len() {
        let key = &symbols[start].0;
        let end = start + symbols[start..].iter().take_while(|s| &s.0 == key).count();
        // Keys arrive sorted and once each, which is all `insert` asks.
        let run = ((start as u64) << 32) | (end - start) as u64;
        if builder.insert(key.as_bytes(), run).is_err() {
            break;
        }
        start = end;
    }
    let map = builder
        .into_inner()
        .ok()
        .and_then(|bytes| Map::new(bytes).ok())
        .unwrap_or_default();
    Arc::new(UnitIndex {
        map,
        symbols: symbols
            .into_iter()
            .map(|(_, file, slot)| (file, slot))
            .collect(),
    })
}

/// Files containing an exact declaration name, without fuzzy matching or
/// the result limit used for interactive symbol search, in module order.
///
/// Each file comes once, however many declarations it has with the name. A
/// file several compilations compile has a view in each one's module, all
/// at one path with the same declarations, and comes as its first view
/// alone.
pub(crate) fn declaring_files(db: &dyn Db, name: &str) -> Vec<FileId> {
    let key = name.to_lowercase();
    let mut files = Vec::new();
    let mut paths: FxHashSet<SmolStr> = FxHashSet::default();
    for &unit in symbol_units(db).iter() {
        db.unwind_if_revision_cancelled();
        let index = unit_index(db, unit);
        let Some(run) = index.map.get(&key) else {
            continue;
        };
        let start = (run >> 32) as usize;
        let len = run as u32 as usize;
        for &(file, slot) in &index.symbols[start..start + len] {
            let Some(source) = db.lookup_file(file) else {
                continue;
            };
            let exact =
                vlie_def::persist::with_archived::<OutlineIndex, _>(db, source, |outline| {
                    outline
                        .0
                        .get()
                        .get(slot)
                        .is_some_and(|s| s.name.as_str() == name)
                })
                .unwrap_or_else(|| {
                    file_symbols(db, source)
                        .get(slot)
                        .is_some_and(|s| s.name == name)
                });
            if exact && paths.insert(source.path(db).clone()) {
                files.push(file);
            }
        }
    }
    files
}

/// Every type the workspace declares, from the modules' indexes, for
/// completion to offer in a type position.
pub(crate) fn workspace_types(db: &dyn Db) -> impl Iterator<Item = &FileSymbol> {
    symbol_units(db)
        .iter()
        .flat_map(move |&unit| unit_types(db, unit).iter())
}

/// Keep only type declarations for completion and imports. Each module
/// depends on its own files, including their current persisted handles.
#[salsa::tracked(returns(ref))]
fn unit_types<'db>(db: &'db dyn Db, unit: SymbolUnit<'db>) -> Box<[FileSymbol]> {
    let mut out = Vec::new();
    for &file in unit_files(db, unit).iter() {
        db.unwind_if_revision_cancelled();
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        if vlie_def::persist::with_archived::<OutlineIndex, _>(db, source, |outline| {
            #[cfg(test)]
            tests::TYPE_READS.set(tests::TYPE_READS.get() + 1);
            for s in outline.0.iter() {
                if let Ok(kind) = rkyv::deserialize::<SymbolKind, rkyv::rancor::Error>(&s.kind)
                    && is_type(kind)
                    && let Some(symbol) = materialize(s, file)
                {
                    out.push(symbol);
                }
            }
        })
        .is_none()
        {
            out.extend(
                file_symbols(db, source)
                    .iter()
                    .filter(|s| is_type(s.kind))
                    .cloned(),
            );
        }
    }
    out.into_boxed_slice()
}

fn is_type(kind: SymbolKind) -> bool {
    matches!(
        kind,
        SymbolKind::Class
            | SymbolKind::Interface
            | SymbolKind::Enum
            | SymbolKind::Record
            | SymbolKind::Annotation
            | SymbolKind::Object
    )
}

fn materialize(s: &ArchivedFileSymbol, file: FileId) -> Option<FileSymbol> {
    let mut symbol = rkyv::deserialize::<FileSymbol, rkyv::rancor::Error>(s).ok()?;
    symbol.file = file;
    Some(symbol)
}

/// The most results a query returns.
const LIMIT: usize = 256;

/// One declaration a symbol search found.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FoundSymbol {
    /// A declaration in a workspace file.
    Workspace(FileSymbol),
    /// A type or member of a classpath archive, which only
    /// [`SearchScope::WorkspaceAndDeps`] searches.
    Library(LibrarySymbol),
}

impl FoundSymbol {
    /// The declared name.
    pub fn name(&self) -> &str {
        match self {
            FoundSymbol::Workspace(symbol) => &symbol.name,
            FoundSymbol::Library(symbol) => &symbol.name,
        }
    }
}

/// A type or member of a classpath archive a symbol search found.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LibrarySymbol {
    /// Its simple name.
    pub name: SmolStr,
    /// Its qualified name as source spells it: `p.Outer.Inner` for a member
    /// type and `p.Outer.method` for a member.
    pub fqn: SmolStr,
    /// The names around it, dotted: its package, then any enclosing class,
    /// or the class that owns a member.
    pub container: SmolStr,
    /// What it declares.
    pub kind: SymbolKind,
}

impl From<LibrarySymbolKind> for SymbolKind {
    fn from(kind: LibrarySymbolKind) -> Self {
        match kind {
            LibrarySymbolKind::Class => SymbolKind::Class,
            LibrarySymbolKind::Interface => SymbolKind::Interface,
            LibrarySymbolKind::Enum => SymbolKind::Enum,
            LibrarySymbolKind::Record => SymbolKind::Record,
            LibrarySymbolKind::Annotation => SymbolKind::Annotation,
            LibrarySymbolKind::Object => SymbolKind::Object,
            LibrarySymbolKind::Method => SymbolKind::Method,
            LibrarySymbolKind::Field => SymbolKind::Field,
            LibrarySymbolKind::Property => SymbolKind::Property,
            LibrarySymbolKind::EnumConstant => SymbolKind::EnumConstant,
        }
    }
}

/// Equal names favor workspace declarations by path and offset, then library
/// declarations in container, then kind order. A file's id depends on the
/// order the files were found in, so it never decides (REQ-0787). Index
/// positions point to declaration data read from the archive or the current
/// file outline.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Candidate<'a> {
    Workspace {
        path: &'a str,
        start: rowan::TextSize,
        unit: usize,
        position: usize,
    },
    Library(&'a LibrarySymbolEntry),
}

/// Field order defines the rank, best first. Only the score descends.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Ranked<'a> {
    score: Reverse<u32>,
    length: usize,
    name: SmolStr,
    candidate: Candidate<'a>,
}

/// The best `bound` candidates seen so far: a max-heap by rank, so its
/// top is the worst kept, which a better candidate replaces.
struct Best<'a> {
    heap: BinaryHeap<Ranked<'a>>,
    /// How many were seen, the kept ones included.
    offered: usize,
    /// The most it keeps.
    bound: usize,
}

impl<'a> Best<'a> {
    fn new(bound: usize) -> Self {
        Best {
            heap: BinaryHeap::with_capacity(bound.min(LIMIT)),
            offered: 0,
            bound,
        }
    }

    fn offer(&mut self, name: &str, score: u32, candidate: Candidate<'a>) {
        self.offered += 1;
        let rank = (Reverse(score), name.len(), name, candidate);
        let into_ranked = || Ranked {
            score: rank.0,
            length: rank.1,
            name: SmolStr::new(rank.2),
            candidate: rank.3,
        };
        if self.heap.len() < self.bound {
            self.heap.push(into_ranked());
        } else if let Some(mut worst) = self.heap.peek_mut()
            && rank
                < (
                    worst.score,
                    worst.length,
                    worst.name.as_str(),
                    worst.candidate,
                )
        {
            *worst = into_ranked();
        }
    }

    /// The candidates kept, best first, cloned out of the indexes.
    fn into_found(self, db: &dyn Db, indexes: &[Arc<UnitIndex>]) -> Vec<FoundSymbol> {
        self.heap
            .into_sorted_vec()
            .into_iter()
            .filter_map(|ranked| match ranked.candidate {
                Candidate::Workspace { unit, position, .. } => {
                    symbol_at_slot(db, indexes[unit].symbols[position]).map(FoundSymbol::Workspace)
                }
                Candidate::Library(entry) => Some(FoundSymbol::Library(LibrarySymbol {
                    name: entry.name.clone(),
                    fqn: entry.qualified_name(),
                    container: entry.container.clone(),
                    kind: entry.kind.into(),
                })),
            })
            .collect()
    }
}

fn symbol_at_slot(db: &dyn Db, (file, slot): (FileId, usize)) -> Option<FileSymbol> {
    let source = db.lookup_file(file)?;
    vlie_def::persist::with_archived::<OutlineIndex, _>(db, source, |outline| {
        materialize(outline.0.get().get(slot)?, file)
    })
    .unwrap_or_else(|| file_symbols(db, source).get(slot).cloned())
}

/// The declarations in `scope` whose names match `query` in any letter
/// case, the best 256 of them, best first: exact, then prefix,
/// camel-case humps, substring, subsequence, and last a workspace name
/// within two edits (REQ-8600, REQ-1316). A classpath type or public or
/// protected member, which [`SearchScope::WorkspaceAndDeps`] adds, matches
/// as a subsequence or better.
pub fn workspace_symbols(db: &dyn Db, query: &str, scope: &SearchScope) -> Vec<FoundSymbol> {
    symbol_matches(db, query, scope).symbols
}

/// A symbol search's answer and how much of it was left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SymbolMatches {
    /// The matches [`workspace_symbols`] returns.
    pub symbols: Vec<FoundSymbol>,
    /// How many declarations matched, the ones over the bound included.
    pub total: usize,
}

/// [`workspace_symbols`] with the number of matches its bound left out.
pub fn symbol_matches(db: &dyn Db, query: &str, scope: &SearchScope) -> SymbolMatches {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullyParsed {
        return SymbolMatches::default();
    }
    let search = SymbolSearch::new(db, SmolStr::new(query), scope.clone());
    ranked_symbols(db, search)
}

#[salsa::interned]
struct SymbolSearch {
    #[returns(ref)]
    query: SmolStr,
    #[returns(ref)]
    scope: SearchScope,
}

pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    ranked_symbols::set_lru_capacity(db, cap);
}

/// Keep recent bounded answers while their module and classpath indexes
/// are unchanged. Availability is a request gate outside the memo.
#[salsa::tracked(lru = 32, returns(clone))]
fn ranked_symbols<'db>(db: &'db dyn Db, search: SymbolSearch<'db>) -> SymbolMatches {
    rank(db, search.query(db), search.scope(db), None, LIMIT)
}

/// Every declaration in `scope` that matches `query` and, with `kind`, is
/// of that kind, best first as [`workspace_symbols`] ranks them. For a
/// caller that applies its own limit and reports what it leaves out, so no
/// bound applies here and nothing is memoized.
pub fn all_symbol_matches(
    db: &dyn Db,
    query: &str,
    scope: &SearchScope,
    kind: Option<SymbolKind>,
) -> Vec<FoundSymbol> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullyParsed {
        return Vec::new();
    }
    rank(db, query, scope, kind, usize::MAX).symbols
}

/// The best `bound` matches and how many there were.
fn rank(
    db: &dyn Db,
    query: &str,
    scope: &SearchScope,
    kind: Option<SymbolKind>,
    bound: usize,
) -> SymbolMatches {
    let lowered = query.to_lowercase();
    let in_scope = scope.files(db);
    let units: Vec<SymbolUnit<'_>> = symbol_units(db)
        .iter()
        .copied()
        .filter(|&unit| {
            in_scope
                .as_ref()
                .is_none_or(|files| unit_files(db, unit).iter().any(|file| files.contains(file)))
        })
        .collect();
    let indexes: Vec<Arc<UnitIndex>> = units.iter().map(|&unit| unit_index(db, unit)).collect();
    let archives: Vec<Arc<LibrarySymbolIndex>> = if scope.includes_dependencies() {
        db.classpath()
            .map(|classpath| {
                classpath
                    .jars(db)
                    .iter()
                    .map(|entry| vlie_stubs::jar_symbol_index(db, entry.jar_id(db)))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let subsequence = Subsequence::new(&lowered);
    // A Levenshtein automaton grows with the query, and a short query
    // already matches almost every name within two edits.
    let typo = (3..=16)
        .contains(&lowered.chars().count())
        .then(|| Levenshtein::new(&lowered, 2).ok())
        .flatten();
    let mut best = Best::new(bound);
    // Two compilation views of one physical file hold identical outlines, so
    // each declaration is offered once at its first view.
    let mut seen_workspace: FxHashSet<(&str, usize)> = FxHashSet::default();
    for (unit, index) in indexes.iter().enumerate() {
        db.unwind_if_revision_cancelled();
        let mut runs: Vec<u64> = Vec::new();
        collect(&index.map, subsequence.clone(), &mut runs);
        if let Some(typo) = &typo {
            collect(&index.map, typo, &mut runs);
        }
        runs.sort_unstable();
        runs.dedup();
        let mut checked = 0usize;
        for run in runs {
            // A run packs its start and length into the halves of a `u64`,
            // as `unit_index` writes it, so each half fits a `u32`.
            let (start, len) = ((run >> 32) as usize, (run & 0xFFFF_FFFF) as usize);
            for position in start..start + len {
                checked += 1;
                if checked.is_multiple_of(1024) {
                    db.unwind_if_revision_cancelled();
                }
                let (file, slot) = index.symbols[position];
                if in_scope
                    .as_ref()
                    .is_some_and(|files| !files.contains(&file))
                {
                    continue;
                }
                let Some(source) = db.lookup_file(file) else {
                    continue;
                };
                let path = source.path(db).as_str();
                if !seen_workspace.insert((path, slot)) {
                    continue;
                }
                let mut rank = |name: &str, start| {
                    best.offer(
                        name,
                        score(name, query, &lowered),
                        Candidate::Workspace {
                            path,
                            start,
                            unit,
                            position,
                        },
                    );
                };
                let archived =
                    vlie_def::persist::with_archived::<OutlineIndex, _>(db, source, |outline| {
                        if let Some(s) = outline.0.get().get(slot)
                            && kind.is_none_or(|kind| {
                                rkyv::deserialize::<SymbolKind, rkyv::rancor::Error>(&s.kind)
                                    .is_ok_and(|found| found == kind)
                            })
                        {
                            rank(s.name.as_str(), TextRange::from(&s.range).start());
                        }
                    });
                if archived.is_none()
                    && let Some(s) = file_symbols(db, source).get(slot)
                    && kind.is_none_or(|kind| s.kind == kind)
                {
                    rank(s.name.as_str(), s.range.start());
                }
            }
        }
    }
    // A class several archives hold is one declaration, and it ranks the same
    // whichever archive offers it.
    let mut seen: FxHashSet<&LibrarySymbolEntry> = FxHashSet::default();
    for archive in &archives {
        db.unwind_if_revision_cancelled();
        let mut checked = 0usize;
        for entry in archive.search(subsequence.clone()) {
            checked += 1;
            if checked.is_multiple_of(1024) {
                db.unwind_if_revision_cancelled();
            }
            if kind.is_none_or(|kind| SymbolKind::from(entry.kind) == kind) && seen.insert(entry) {
                best.offer(
                    &entry.name,
                    score(&entry.name, query, &lowered),
                    Candidate::Library(entry),
                );
            }
        }
    }
    SymbolMatches {
        total: best.offered,
        symbols: best.into_found(db, &indexes),
    }
}

fn collect<A: Automaton>(map: &Map<Vec<u8>>, automaton: A, runs: &mut Vec<u64>) {
    let mut stream = map.search(automaton).into_stream();
    while let Some((_, run)) = stream.next() {
        runs.push(run);
    }
}

/// How well `name` matches: exact, an abbreviation by the query's capitals,
/// prefix, camel-case humps, substring and subsequence in that order, a
/// case-sensitive match a step above its case-insensitive one, and a typo
/// match last. The abbreviation outranks a prefix because a user who types
/// `AD` means `AbstractDeserializer`, not `ADMIN` (REQ-1344).
fn score(name: &str, query: &str, lowered: &str) -> u32 {
    let case = u32::from(name.starts_with(query));
    if name.is_ascii() && query.is_ascii() {
        if name.eq_ignore_ascii_case(lowered) {
            return 1000 + case;
        }
        // Typo-only ASCII matches cannot match a prefix or any run of humps.
        if !is_subsequence_ascii(lowered.as_bytes(), name.as_bytes()) {
            return 100;
        }
        if abbreviation_matches(name, query) {
            return 900;
        }
        if name.len() >= lowered.len()
            && name.as_bytes()[..lowered.len()].eq_ignore_ascii_case(lowered.as_bytes())
        {
            return 800 + case;
        }
        if camel_case_matches(name, query) {
            return 600;
        }
        if contains_ascii_ci(name.as_bytes(), lowered.as_bytes()) {
            return 500;
        }
        return 300;
    }
    let name_lower = name.to_lowercase();
    if name_lower == lowered {
        return 1000 + case;
    }
    // Typo-only ASCII matches cannot match a prefix or any run of humps.
    if name.is_ascii() && !is_subsequence(lowered, &name_lower) {
        return 100;
    }
    if abbreviation_matches(name, query) {
        return 900;
    }
    if name_lower.starts_with(lowered) {
        return 800 + case;
    }
    if camel_case_matches(name, query) {
        return 600;
    }
    if name_lower.contains(lowered) {
        return 500;
    }
    if is_subsequence(lowered, &name_lower) {
        return 300;
    }
    100
}

fn is_subsequence(needle: &str, hay: &str) -> bool {
    let mut hay = hay.chars();
    needle.chars().all(|c| hay.any(|h| h == c))
}

fn is_subsequence_ascii(lowered_needle: &[u8], hay: &[u8]) -> bool {
    let mut hay = hay.iter();
    lowered_needle
        .iter()
        .all(|&n| hay.any(|&h| h.to_ascii_lowercase() == n))
}

fn contains_ascii_ci(hay: &[u8], lowered_needle: &[u8]) -> bool {
    if lowered_needle.is_empty() {
        return true;
    }
    hay.windows(lowered_needle.len())
        .any(|window| window.eq_ignore_ascii_case(lowered_needle))
}

/// Whether `query` spells a prefix of each of a run of `name`'s humps, from
/// the first: `NPE` and `NuPoEx` both match `NullPointerException`.
pub(crate) fn camel_case_matches(name: &str, query: &str) -> bool {
    let query: Vec<char> = query.chars().collect();
    if query.is_empty() {
        return false;
    }
    let humps = humps(name);
    let mut reachable = vec![false; query.len() + 1];
    let mut next = vec![false; query.len() + 1];
    reachable[0] = true;
    for hump in &humps {
        next.fill(false);
        let mut any = false;
        for start in 0..query.len() {
            if !reachable[start] {
                continue;
            }
            for (offset, (h, q)) in hump.iter().zip(&query[start..]).enumerate() {
                if !h.to_lowercase().eq(q.to_lowercase()) {
                    break;
                }
                let end = start + offset + 1;
                if end == query.len() {
                    return true;
                }
                next[end] = true;
                any = true;
            }
        }
        if !any {
            return false;
        }
        std::mem::swap(&mut reachable, &mut next);
    }
    false
}

/// Whether `query` starts with a capital and holds two or more, and each
/// capital with the letters after it spells a prefix of one of `name`'s
/// humps, in order from the first: `AD` and `AbDe` match
/// `AbstractDeserializer`, and `AD` doesn't match `ADMIN`, one hump.
fn abbreviation_matches(name: &str, query: &str) -> bool {
    let mut chars = query.chars();
    if !chars.next().is_some_and(char::is_uppercase) || !chars.any(char::is_uppercase) {
        return false;
    }
    let mut parts: Vec<Vec<char>> = Vec::new();
    for c in query.chars() {
        if c.is_uppercase() {
            parts.push(vec![c]);
        } else if let Some(part) = parts.last_mut() {
            part.push(c);
        } else {
            return false;
        }
    }
    let humps = humps(name);
    parts.len() >= 2
        && parts.len() <= humps.len()
        && parts.iter().zip(&humps).all(|(part, hump)| {
            hump.first() == part.first()
                && part.len() <= hump.len()
                && part
                    .iter()
                    .zip(hump)
                    .all(|(q, h)| q.to_lowercase().eq(h.to_lowercase()))
        })
}

/// `name` split where a capital letter, a digit run or an underscore
/// starts a new word.
fn humps(name: &str) -> Vec<Vec<char>> {
    let mut out: Vec<Vec<char>> = Vec::new();
    let mut previous: Option<char> = None;
    for c in name.chars() {
        if c == '_' || c == '$' {
            previous = None;
            continue;
        }
        let starts = match previous {
            None => true,
            Some(p) => {
                (c.is_uppercase() && !p.is_uppercase())
                    || (c.is_ascii_digit() != p.is_ascii_digit())
            }
        };
        if starts || out.is_empty() {
            out.push(Vec::new());
        }
        if let Some(last) = out.last_mut() {
            last.push(c);
        }
        previous = Some(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use salsa::Setter;
    use vlie_salsa::TestDb;

    use super::*;

    thread_local! {
        /// The modules whose index `unit_index` built, in order.
        pub(super) static REBUILT: RefCell<Vec<SmolStr>> = const { RefCell::new(Vec::new()) };
        pub(super) static TYPE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// REQ-8357, REQ-8601: an edit rebuilds its own module's index and no
    /// other.
    #[test]
    fn an_edit_rebuilds_only_its_module() {
        let mut db = TestDb::new();
        let (a_file, a_id) = db.add_java("package a;\nclass Alpha {}");
        let (_, b_id) = db.add_java("package b;\nclass Beta {}");
        db.seal_workspace();
        let by_file = BTreeMap::from([(a_id, SmolStr::new("a")), (b_id, SmolStr::new("b"))]);
        // No module edges stated, so each module sees every other.
        let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
        db.db_mut().set_module_assignments(assignments);
        let type_names = |db: &TestDb| {
            workspace_types(db.db())
                .map(|s| s.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(type_names(&db), ["Alpha", "Beta"]);
        assert_eq!(
            names(&workspace_symbols(db.db(), "Beta", &SearchScope::Workspace)),
            ["Beta"]
        );
        REBUILT.with(|r| r.borrow_mut().clear());

        a_file
            .set_text(db.db_mut())
            .to(vlie_salsa::SourceText::from(
                "package a;\nclass Alpha {}\nclass Gamma {}",
            ));
        assert_eq!(
            names(&workspace_symbols(
                db.db(),
                "Gamma",
                &SearchScope::Workspace
            )),
            ["Gamma"]
        );
        assert_eq!(type_names(&db), ["Alpha", "Gamma", "Beta"]);
        assert_eq!(REBUILT.with(|r| r.borrow().clone()), [SmolStr::new("a")]);
    }

    fn names(found: &[FoundSymbol]) -> Vec<&str> {
        found
            .iter()
            .map(|s| match s {
                FoundSymbol::Workspace(s) => s.name.as_str(),
                FoundSymbol::Library(s) => s.name.as_str(),
            })
            .collect()
    }

    fn workspace() -> TestDb {
        let mut db = TestDb::new();
        db.add_java(
            "package p;\nclass NullPointerChecker { void checkNull() {} int nullCount; }\n\
             class Nullable {}\nclass Null {}",
        );
        db.add_kotlin("package k\nclass Pointer\nfun nothing() {}");
        db.seal_workspace();
        db
    }

    #[test]
    fn matches_rank_exact_prefix_humps_and_subsequence() {
        let db = workspace();
        // `nullCount` matches the query's own letter case, so it ranks
        // above `Nullable`.
        assert_eq!(
            names(&workspace_symbols(db.db(), "null", &SearchScope::Workspace)),
            [
                "Null",
                "nullCount",
                "Nullable",
                "NullPointerChecker",
                "checkNull"
            ]
        );
        assert_eq!(
            names(&workspace_symbols(db.db(), "NPC", &SearchScope::Workspace)),
            ["NullPointerChecker"]
        );
        // Any letter case.
        assert_eq!(
            names(&workspace_symbols(
                db.db(),
                "POINTER",
                &SearchScope::Workspace
            )),
            ["Pointer", "NullPointerChecker"]
        );
    }

    /// RES-1078 F6: `AD` means `AbstractDeserializer`, so the abbreviation
    /// ranks above the prefix matches `ADMIN` and `add` (REQ-1344).
    #[test]
    fn capitals_on_the_humps_rank_above_a_prefix() {
        let mut db = TestDb::new();
        db.add_java(
            "package p;\nclass AbstractDeserializer {}\nclass ADMIN {}\n\
             class Box { void add() {} }",
        );
        db.seal_workspace();
        assert_eq!(
            names(&workspace_symbols(db.db(), "AD", &SearchScope::Workspace)),
            ["AbstractDeserializer", "ADMIN", "add"]
        );
    }

    #[test]
    fn a_typo_still_finds_the_name() {
        let db = workspace();
        assert_eq!(
            names(&workspace_symbols(
                db.db(),
                "Pionter",
                &SearchScope::Workspace
            )),
            ["Pointer"]
        );
    }

    #[test]
    fn a_symbol_names_its_container_and_file() {
        let db = workspace();
        let found = workspace_symbols(db.db(), "checkNull", &SearchScope::Workspace);
        let FoundSymbol::Workspace(found) = &found[0] else {
            panic!("expected a workspace symbol")
        };
        assert_eq!(found.container, "p.NullPointerChecker");
        assert_eq!(found.kind, SymbolKind::Method);
        let kotlin = workspace_symbols(db.db(), "nothing", &SearchScope::Workspace);
        let FoundSymbol::Workspace(kotlin) = &kotlin[0] else {
            panic!("expected a workspace symbol")
        };
        assert_eq!(
            (kotlin.container.as_str(), kotlin.kind),
            ("k", SymbolKind::Function)
        );
    }

    #[test]
    fn humps_split_on_case_digits_and_underscores() {
        let split: Vec<String> = humps("parseHTTP2_Response")
            .into_iter()
            .map(|h| h.into_iter().collect())
            .collect();
        assert_eq!(split, ["parse", "HTTP", "2", "Response"]);
        assert!(camel_case_matches("NullPointerException", "NuPoEx"));
        assert!(!camel_case_matches("NullPointerException", "NPX"));
    }

    /// A file two modules compile has a view in each, at one path. The
    /// declaring files name it once, as its first view, though another
    /// module's file comes between the views, and name a file once whatever
    /// overloads it declares, in Java and Kotlin.
    #[test]
    fn declaring_files_name_each_physical_file_once() {
        use vlie_salsa::Language;

        for (language, path, shared, other) in [
            (
                Language::Java,
                "shared/Pair.java",
                "class Pair { void pair() {} void pair(int a) {} }",
                "class Other { void pair() {} void pair(int a) {} }",
            ),
            (
                Language::Kotlin,
                "shared/pair.kt",
                "fun pair() {}\nfun pair(a: Int) {}",
                "class Other { fun pair() {}\n fun pair(a: Int) {} }",
            ),
        ] {
            let mut db = TestDb::new();
            let first = db.add_file_at(path, shared, language).1;
            let between = db.add_file_lang(other, language).1;
            let second = db.add_file_at(path, shared, language).1;
            db.seal_workspace();
            let by_file = BTreeMap::from([
                (first, SmolStr::new("a")),
                (between, SmolStr::new("b")),
                (second, SmolStr::new("c")),
            ]);
            let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
            db.db_mut().set_module_assignments(assignments);
            assert_eq!(declaring_files(db.db(), "pair"), [first, between], "{path}");
        }
    }

    /// ADR-0452: a warm start reads an unchanged file's stored outline,
    /// which names the file by this process's id.
    #[test]
    fn a_stored_outline_serves_the_unchanged_file_under_its_new_id() {
        use vlie_common::ContentHash;
        use vlie_salsa::{AvailabilityLevel, Language, VlieDatabase};

        let text = "package p; class A { int size; void grow() {} }";
        let file = |db: &VlieDatabase, id: u32| {
            SourceFile::new(
                db,
                FileId::new(id),
                vlie_salsa::SourceText::from(text),
                ContentHash::of(text),
                Language::Java,
                "p/A.java".into(),
            )
        };
        let dir = tempfile::tempdir().unwrap();
        let store = vlie_def::persist::CheckoutStore::new(
            vlie_store::Store::shared(dir.path()).unwrap(),
            dir.path(),
        );
        let indexes = [vlie_def::persist::erased::<OutlineIndex>()];

        let mut cold = VlieDatabase::new();
        cold.set_availability(AvailabilityLevel::FullyParsed);
        let a = file(&cold, 1);
        let expected = file_symbols(&cold, a);
        assert!(expected.iter().any(|s| s.name == "grow"));
        assert_eq!(
            vlie_def::persist::persist(&cold, &store, &[a], &indexes).unwrap(),
            1
        );

        let mut warm = VlieDatabase::new();
        warm.set_availability(AvailabilityLevel::FullyParsed);
        let a = file(&warm, 9);
        assert_eq!(
            vlie_def::persist::load(&mut warm, &store, &[a], &indexes),
            1
        );
        let loaded = vlie_def::persist::stored::<OutlineIndex>(&warm, a).unwrap();
        assert_eq!(loaded.len(), expected.len());
        assert!(loaded.iter().all(|s| s.file == FileId::new(9)));
        assert_eq!(loaded[0].name, expected[0].name);
        assert_eq!(loaded[0].range, expected[0].range);

        let id = a.file_id(&warm);
        warm.insert_file(id, a);
        let workspace = vlie_salsa::Workspace::new(&warm, Arc::from([id]));
        warm.set_workspace(workspace);
        TYPE_READS.set(0);
        for _ in 0..2 {
            let types: Vec<_> = workspace_types(&warm)
                .map(|s| (s.name.as_str(), s.file))
                .collect();
            assert_eq!(types, [("A", id)]);
        }
        assert_eq!(TYPE_READS.get(), 1);
    }

    /// The workspace declarations matching `query` across the workspace.
    fn search(db: &dyn Db, query: &str) -> Vec<FileSymbol> {
        workspace_symbols(db, query, &SearchScope::Workspace)
            .into_iter()
            .filter_map(|found| match found {
                FoundSymbol::Workspace(symbol) => Some(symbol),
                FoundSymbol::Library(_) => None,
            })
            .collect()
    }

    #[test]
    fn a_name_run_preserves_overloads_and_their_source_order_after_an_edit() {
        let mut db = TestDb::new();
        let (a, first) = db.add_java("class A { void café() {} void café(int i) {} }");
        let (_, second) = db.add_java("class B { void café() {} }");
        db.seal_workspace();
        let found = search(db.db(), "CAFÉ");
        assert_eq!(
            found.iter().map(|s| s.file).collect::<Vec<_>>(),
            [first, first, second]
        );
        assert!(found[0].range.start() < found[1].range.start());
        db.set_file_text(a, "class A {}");
        let after = search(db.db(), "CAFÉ");
        assert_eq!(after, found[2..]);
    }

    /// A source root scope keeps the declarations of the files under it.
    #[test]
    fn a_source_root_scope_keeps_its_own_files() {
        let mut db = TestDb::new();
        db.add_file_at(
            "/w/core/src/p/Widget.java",
            "package p;\nclass Widget {}",
            vlie_salsa::Language::Java,
        );
        db.add_file_at(
            "/w/app/src/q/WidgetView.java",
            "package q;\nclass WidgetView {}",
            vlie_salsa::Language::Java,
        );
        db.seal_workspace();
        let found = |scope: &SearchScope| -> Vec<String> {
            workspace_symbols(db.db(), "Widget", scope)
                .iter()
                .map(|f| f.name().to_owned())
                .collect()
        };
        assert_eq!(found(&SearchScope::Workspace), ["Widget", "WidgetView"]);
        let core = SearchScope::SourceRoot(std::path::PathBuf::from("/w/core/src"));
        assert_eq!(found(&core), ["Widget"]);
        let none = SearchScope::SourceRoot(std::path::PathBuf::from("/w/other"));
        assert!(found(&none).is_empty());
    }

    /// A workspace scope reads no classpath, and with no classpath the
    /// dependencies add nothing.
    #[test]
    fn the_dependency_scope_adds_only_classpath_classes() {
        let db = workspace();
        let workspace_only = workspace_symbols(db.db(), "Null", &SearchScope::Workspace);
        let with_deps = workspace_symbols(db.db(), "Null", &SearchScope::WorkspaceAndDeps);
        assert_eq!(workspace_only, with_deps);
        assert!(
            with_deps
                .iter()
                .all(|found| matches!(found, FoundSymbol::Workspace(_)))
        );
    }

    /// REQ-7432: a symbol search over the dependencies finds an archive's
    /// types and the public and protected members of its classes, from the
    /// archive's own symbol index.
    #[test]
    fn the_dependency_scope_finds_library_types_and_members() {
        let archive = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-stubs/tests/fixtures/java-fixtures.jar");
        let hash =
            *vlie_common::ContentHash::of_bytes(&std::fs::read(&archive).unwrap()).as_bytes();
        let mut db = TestDb::new();
        db.add_java("package p; class Builder {}");
        db.seal_workspace();
        let entry = vlie_salsa::JarEntry::new(archive, hash);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
        db.db_mut().set_classpath(classpath);
        let library = |query: &str| -> Vec<(String, SymbolKind)> {
            workspace_symbols(db.db(), query, &SearchScope::WorkspaceAndDeps)
                .into_iter()
                .filter_map(|found| match found {
                    FoundSymbol::Library(symbol) => Some((symbol.fqn.to_string(), symbol.kind)),
                    FoundSymbol::Workspace(_) => None,
                })
                .collect()
        };

        assert!(library("Gauge").contains(&("com.example.Gauge".into(), SymbolKind::Interface)));
        assert!(library("Lid").contains(&("com.example.Box.Lid".into(), SymbolKind::Class)));
        // The members of `Gauge` and `Box` take part, a package-private
        // field and a constructor do not.
        let builders = library("builder");
        assert_eq!(
            builders
                .iter()
                .filter(|(name, kind)| name == "com.example.Gauge.builder"
                    && *kind == SymbolKind::Method)
                .count(),
            1
        );
        assert!(library("task").contains(&("com.example.Box.task".into(), SymbolKind::Method)));
        assert!(
            library("shared")
                .iter()
                .all(|(name, _)| !name.ends_with("Box.shared"))
        );
        assert!(
            library("Box")
                .iter()
                .all(|(name, _)| !name.ends_with("Box.Box"))
        );
        // The workspace's own `Builder` ranks ahead of the library's `builder`.
        let ranked = workspace_symbols(db.db(), "Builder", &SearchScope::WorkspaceAndDeps);
        assert!(matches!(ranked.first(), Some(FoundSymbol::Workspace(_))));
        assert!(ranked.len() > 1);
        // A workspace-only search reads no archive.
        assert!(
            workspace_symbols(db.db(), "builder", &SearchScope::Workspace)
                .iter()
                .all(|found| matches!(found, FoundSymbol::Workspace(_)))
        );
    }

    /// Replacing the classpath's archive on the same database drops the old
    /// archive's symbols from the next answer and brings in the new one's.
    #[test]
    fn a_changed_classpath_changes_the_library_symbols() {
        let fixtures =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-stubs/tests/fixtures");
        let entry = |name: &str| {
            let path = fixtures.join(name);
            let hash = *vlie_common::ContentHash::of_archive(&path)
                .unwrap()
                .as_bytes();
            vlie_salsa::JarEntry::new(path, hash)
        };
        let mut db = TestDb::new();
        db.seal_workspace();
        let use_archive = |db: &mut TestDb, name: &str| {
            let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry(name)].into());
            db.db_mut().set_classpath(classpath);
        };
        let library = |db: &TestDb, query: &str| -> Vec<SmolStr> {
            workspace_symbols(db.db(), query, &SearchScope::WorkspaceAndDeps)
                .into_iter()
                .filter_map(|found| match found {
                    FoundSymbol::Library(symbol) => Some(symbol.fqn),
                    FoundSymbol::Workspace(_) => None,
                })
                .collect()
        };
        use_archive(&mut db, "java-fixtures.jar");
        assert!(library(&db, "Gauge").contains(&"com.example.Gauge".into()));
        assert!(library(&db, "DataPoint").is_empty());
        use_archive(&mut db, "kotlin-fixtures.jar");
        assert!(library(&db, "Gauge").is_empty());
        assert!(library(&db, "DataPoint").contains(&"com.example.DataPoint".into()));
    }

    #[test]
    fn equal_names_keep_workspace_positions_before_library_qualified_names() {
        let classes = tempfile::tempdir().unwrap();
        for package in ["z", "a"] {
            let dir = classes.path().join(package);
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join("Clock.class"), []).unwrap();
        }
        let mut db = TestDb::new();
        db.add_java("package p; class A { class Clock {} } class B { class Clock {} }");
        db.add_java("package q; class Clock {}");
        db.seal_workspace();
        let entry = vlie_salsa::JarEntry::new(classes.path().to_owned(), [0xc1; 16]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
        db.db_mut().set_classpath(classpath);

        let found = workspace_symbols(db.db(), "Clock", &SearchScope::WorkspaceAndDeps);
        let containers: Vec<_> = found
            .iter()
            .map(|symbol| match symbol {
                FoundSymbol::Workspace(s) => s.container.as_str(),
                FoundSymbol::Library(s) => s.container.as_str(),
            })
            .collect();
        assert_eq!(containers, ["p.A", "p.B", "q", "a", "z"]);
    }

    /// A query that matches more than [`LIMIT`] declarations returns the
    /// best [`LIMIT`], in rank order, as sorting all of them would.
    #[test]
    fn a_broad_query_keeps_the_best_of_its_matches() {
        let mut db = TestDb::new();
        let mut text = String::from("package p;\n");
        for n in 0..(LIMIT + 40) {
            text.push_str(&format!("class Item{n} {{}}\n"));
        }
        text.push_str("class Item {}\n");
        db.add_java(&text);
        db.seal_workspace();
        let found = search(db.db(), "Item");
        assert_eq!(found.len(), LIMIT);
        assert_eq!(found[0].name, "Item");
        let lengths: Vec<usize> = found.iter().map(|s| s.name.len()).collect();
        assert!(lengths.windows(2).all(|w| w[0] <= w[1]), "{lengths:?}");
        // Every one-digit and two-digit name made the cut before any
        // three-digit one.
        assert!(found.iter().any(|s| s.name == "Item99"));
        assert!(found.iter().all(|s| s.name != "Item295"));
    }

    /// The module partition groups the workspace's files by module once,
    /// in the order each module's first file comes.
    #[test]
    fn the_partition_groups_files_by_module() {
        let mut db = TestDb::new();
        let (_, a) = db.add_java("package a;\nclass A {}");
        let (_, b) = db.add_java("package b;\nclass B {}");
        let (_, c) = db.add_java("package a;\nclass C {}");
        db.seal_workspace();
        let by_file = BTreeMap::from([
            (a, SmolStr::new("m1")),
            (b, SmolStr::new("m2")),
            (c, SmolStr::new("m1")),
        ]);
        let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
        db.db_mut().set_module_assignments(assignments);
        let units = symbol_units(db.db());
        let modules: Vec<&str> = units.iter().map(|u| u.module(db.db()).as_str()).collect();
        assert_eq!(modules, ["m1", "m2"]);
        assert_eq!(&*unit_files(db.db(), units[0]), &[a, c]);
        assert_eq!(&*unit_files(db.db(), units[1]), &[b]);

        let reassigned = BTreeMap::from([
            (a, SmolStr::new("m1")),
            (b, SmolStr::new("m2")),
            (c, SmolStr::new("m3")),
        ]);
        let assignments = vlie_salsa::ModuleAssignments::new(db.db(), reassigned, BTreeMap::new());
        db.db_mut().set_module_assignments(assignments);
        let units = symbol_units(db.db());
        assert_eq!(units.len(), 3);
        assert_eq!(&*unit_files(db.db(), units[0]), &[a]);
        assert_eq!(&*unit_files(db.db(), units[1]), &[b]);
        assert_eq!(units[2].module(db.db()), "m3");
        assert_eq!(&*unit_files(db.db(), units[2]), &[c]);
    }

    #[test]
    fn score_ranks_all_tiers_consistently_for_ascii_and_unicode() {
        let check = |name: &str, query: &str, expected: u32| {
            let lowered = query.to_lowercase();
            assert_eq!(
                score(name, query, &lowered),
                expected,
                "name={name:?} query={query:?}"
            );
        };
        check("Null", "Null", 1001);
        check("Null", "null", 1000);
        check("AbstractDeserializer", "AD", 900);
        check("NullPointer", "Null", 801);
        check("NullPointer", "null", 800);
        check("NullPointerException", "npe", 600);
        check("checkNull", "null", 500);
        check("NullPointerChecker", "nr", 300);
        check("Pointer", "Pionter", 100);
        check("café", "CAFÉ", 1000);
        check("café", "café", 1001);
        check("kelvin", "\u{212A}", 800);
    }

    #[test]
    fn camel_case_handles_adversarial_humps_without_backtracking() {
        let name = format!("{}X", "Aa".repeat(30) + &"Bb".repeat(30));
        let query = format!("{}x", "a".repeat(30));
        assert!(!camel_case_matches(&name, &query));
        assert!(camel_case_matches("ÜberÄpfel", "üä"));
        assert!(!camel_case_matches("NullPointer", ""));
    }

    #[test]
    fn shared_file_across_compilations_appears_once_in_workspace_symbols() {
        let text = "package p\nclass SharedType\nfun sharedFun() {}\n";
        let mut db = TestDb::new();
        let (_, first) = db.add_file_at("shared/Shared.kt", text, vlie_salsa::Language::Kotlin);
        let (_, second) = db.add_file_at("shared/Shared.kt", text, vlie_salsa::Language::Kotlin);
        db.seal_workspace();
        let by_file = BTreeMap::from([(first, SmolStr::new("a")), (second, SmolStr::new("b"))]);
        let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
        db.db_mut().set_module_assignments(assignments);
        let found = symbol_matches(db.db(), "SharedType", &SearchScope::Workspace);
        assert_eq!(found.total, 1);
        assert_eq!(found.symbols.len(), 1);
        let all = all_symbol_matches(db.db(), "sharedFun", &SearchScope::Workspace, None);
        assert_eq!(all.len(), 1);
    }
}
