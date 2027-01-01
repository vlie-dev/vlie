// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The word filter (ADR-0452): each file's identifiers in a Bloom filter, so
//! a search tests a name against a file in four bit reads and reads only the
//! files whose filter accepts it (REQ-7431).
//!
//! A Bloom filter never omits a member and may accept a non-member, which is
//! the word index's contract (REQ-1315): find references confirms every
//! candidate by resolution (REQ-7433), so a false positive costs one file's
//! resolution and never a wrong result.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};
use vlie_item_tree::persist::PerFileIndex;
use vlie_salsa::{Db, SourceFile};
use vlie_store::Table;
use vlie_syntax_kind::SyntaxKind;

use vlie_name_resolution::operator_functions;

impl ArchivedWordFilter {
    fn may_contain(&self, word: &str) -> bool {
        if !self.bits.len().is_power_of_two() {
            return true;
        }
        let Some(len) = self.bits.len().checked_mul(64) else {
            return true;
        };
        positions(word, len).all(|bit| self.bits[bit / 64].to_native() & (1 << (bit % 64)) != 0)
    }
}

/// Whether the file may spell any of the names, including implicit Kotlin
/// calls represented by the word filter. Uses the shared or persisted filter
/// when available, without resolving declarations.
pub fn may_spell(db: &dyn Db, file: SourceFile, names: &[smol_str::SmolStr]) -> bool {
    let mut words = names.iter().map(|name| filter_word(name));
    if let Some(filter) = shared_word_filter(db, file) {
        return words.any(|word| filter.may_contain(word));
    }
    vlie_item_tree::persist::with_archived::<WordFilterIndex, _>(db, file, |filter| {
        words.clone().any(|word| filter.may_contain(word))
    })
    .unwrap_or_else(|| {
        let filter = file_word_filter(db, file);
        words.any(|word| filter.may_contain(word))
    })
}

fn shared_word_filter(db: &dyn Db, file: SourceFile) -> Option<Arc<WordFilter>> {
    let hash = file.content_hash(db);
    let language = file.language(db);
    let filter = file
        .shared(db)?
        .matching(hash, language)?
        .word_filter()?
        .downcast::<WordFilter>()
        .ok()?;
    // Track `persisted` on the shared-cache hit path so callers that fall back
    // to `with_archived` never drop their `persisted` dependency on re-execution.
    let _ = file.persisted(db);
    Some(filter)
}

/// The word a filter holds for a Kotlin file that may destructure a value,
/// which calls `component1`, `component2` and so on. No file spells it.
const DESTRUCTURES: &str = "component#";

/// The word that stands for `name` in a filter. Every `componentN` has the
/// same one, which no file spells. A file that spells a `componentN` or may
/// destructure a value holds it, so one probe covers both.
pub fn filter_word(name: &str) -> &str {
    if vlie_name_resolution::is_component_name(name) {
        DESTRUCTURES
    } else {
        name
    }
}

/// The names of the functions that the Kotlin token `text` of `kind`, after
/// the significant token `previous`, can call without spelling them.
pub fn called_words(
    previous: SyntaxKind,
    kind: SyntaxKind,
    text: &str,
) -> impl Iterator<Item = &'static str> {
    use SyntaxKind as S;
    let destructures = matches!(kind, S::L_PAREN | S::L_BRACKET)
        && matches!(
            previous,
            S::KT_VAL_KW | S::KT_VAR_KW | S::L_BRACE | S::L_PAREN | S::COMMA
        );
    let constructs: &[&str] = match kind {
        S::KT_FOR_KW => &["iterator", "hasNext", "next"],
        _ if text == "by" => &["getValue", "setValue", "provideDelegate"],
        // Any call can call a value.
        S::L_PAREN | S::L_BRACE => &["invoke"],
        _ => &[],
    };
    operator_functions(kind)
        .iter()
        .map(|function| function.as_str())
        .chain(constructs.iter().copied())
        .chain(destructures.then_some(DESTRUCTURES))
}

/// The fewest bits a filter has: about 300 distinct identifiers at a 1 %
/// false positive rate with [`HASHES`] hash functions.
const MIN_BITS: usize = 2048;

/// The hash functions each word sets a bit for.
const HASHES: u32 = 4;

/// The bits a filter gives each distinct word, about a 1 % false positive
/// rate at [`HASHES`] functions, before rounding up to a power of two.
const BITS_PER_WORD: usize = 10;

/// The identifiers one file spells, as a Bloom filter.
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
pub struct WordFilter {
    /// The filter's bits, a power of two of them, 64 to a word.
    bits: Box<[u64]>,
}

impl WordFilter {
    /// The filter of `words`, sized for their count, in steps of a power of
    /// two from 2,048 bits.
    pub fn new<'w>(words: impl IntoIterator<Item = &'w str>) -> Self {
        let distinct: FxHashSet<&'w str> = words.into_iter().collect();
        Self::from_distinct(&distinct)
    }

    fn from_distinct(distinct: &FxHashSet<&str>) -> Self {
        let wanted = distinct.len().saturating_mul(BITS_PER_WORD).max(MIN_BITS);
        let mut bits = vec![0u64; wanted.next_power_of_two() / 64].into_boxed_slice();
        let len = bits
            .len()
            .checked_mul(64)
            .expect("invariant: Bloom filter bit count fits in usize");
        for &word in distinct {
            for bit in positions(word, len) {
                bits[bit / 64] |= 1 << (bit % 64);
            }
        }
        WordFilter { bits }
    }

    /// Whether the file may spell `word`: always when it does, and for about
    /// one word in a hundred it doesn't.
    pub fn may_contain(&self, word: &str) -> bool {
        if !self.bits.len().is_power_of_two() {
            return true;
        }
        let Some(len) = self.bits.len().checked_mul(64) else {
            return true;
        };
        positions(word, len).all(|bit| self.bits[bit / 64] & (1 << (bit % 64)) != 0)
    }
}

/// The bit each hash function picks for `word` in a table of `len` bits, a
/// power of two, by double hashing one 64-bit hash.
fn positions(word: &str, len: usize) -> impl Iterator<Item = usize> {
    let hash = xxhash_rust::xxh3::xxh3_64(word.as_bytes());
    let first = hash as u32;
    // Odd, so the steps visit distinct bits of a power-of-two table.
    let step = (hash >> 32) as u32 | 1;
    let mask = len - 1;
    (0..HASHES).map(move |i| first.wrapping_add(i.wrapping_mul(step)) as usize & mask)
}

/// The word filter of `file`: the stored one while the file's content is
/// unchanged, so a warm start parses no closed file for it, and else one
/// built from the tokens the file's lexer gives, which a syntax tree holds
/// alike, so no tree is built for it.
///
/// Every token spelled like an identifier goes in, keywords included, so a
/// Kotlin soft keyword used as a name, such as `value`, is never omitted.
/// A short Kotlin string-template token contributes its identifier, and a
/// Kotlin operator or construct the names of the functions it can call by
/// convention ([`called_words`]).
#[salsa::tracked(returns(clone))]
pub fn file_word_filter(db: &dyn Db, file: SourceFile) -> Arc<WordFilter> {
    let hash = file.content_hash(db);
    let language = file.language(db);
    let shared = file
        .shared(db)
        .and_then(|shared| shared.matching(hash, language).cloned());
    if let Some(artifacts) = &shared
        && let Some(filter) = artifacts
            .word_filter()
            .and_then(|any| any.downcast::<WordFilter>().ok())
    {
        // Track `persisted` on the shared-cache hit path so re-execution after
        // `persisted` updates never drops that dependency and backdates.
        let _ = file.persisted(db);
        return filter;
    }
    let filter =
        vlie_item_tree::persist::stored::<WordFilterIndex>(db, file).unwrap_or_else(|| {
            Arc::new(WordFilter::from_distinct(&words(
                file.content(db),
                language,
            )))
        });
    if let Some(artifacts) = &shared {
        artifacts.set_word_filter(Arc::clone(&filter) as Arc<dyn std::any::Any + Send + Sync>);
    }
    filter
}

/// Every distinct name `content` spells in `language`, without its backticks,
/// the functions each Kotlin operator or construct can call by convention,
/// and no name for a language Vlie doesn't analyze.
pub fn words(content: &str, language: vlie_salsa::Language) -> FxHashSet<&str> {
    let mut words = FxHashSet::default();
    let mut previous = SyntaxKind::WHITESPACE;
    for_each_token(content, language, |kind, text| {
        if let Some(word) = spelled_name(kind, text) {
            words.insert(word);
            if filter_word(word) == DESTRUCTURES {
                words.insert(DESTRUCTURES);
            }
        }
        if language.is_kotlin() {
            for called in called_words(previous, kind, text) {
                words.insert(called);
            }
            if !kind.is_trivia() {
                previous = kind;
            }
        }
    });
    words
}

/// Visit the kind and text of each token of `content` in `language`, and of
/// none for a language Vlie doesn't analyze.
pub(crate) fn for_each_token<'c>(
    content: &'c str,
    language: vlie_salsa::Language,
    mut visit: impl FnMut(SyntaxKind, &'c str),
) {
    let lexed = match language {
        vlie_salsa::Language::Java => vlie_parse_queries::lexer::java::token_stream(content),
        vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript => {
            vlie_parse_queries::lexer::kotlin::token_stream(content)
        }
        _ => return,
    };
    let mut end = 0usize;
    for token in &lexed.tokens {
        let start = end;
        // A token's length is a byte count of the text it came from.
        end = start.saturating_add(token.len as usize);
        if let Some(text) = content.get(start..end) {
            visit(token.kind, text);
        }
    }
}

/// The name a token spells: an identifier's or a keyword's own text without
/// backticks, and the one a short Kotlin string-template entry reads.
pub fn spelled_name(kind: SyntaxKind, text: &str) -> Option<&str> {
    if kind == SyntaxKind::STRING_REF {
        return Some(vlie_parse_queries::lexer::kotlin_literal::kotlin_string_ref_name(text));
    }
    if let Some(word) = text.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
        return (!word.is_empty()).then_some(word);
    }
    if kind == SyntaxKind::IDENT && !text.is_empty() {
        return Some(text);
    }
    vlie_core::is_java_identifier(text).then_some(text)
}

/// The word filter as a per-file index in the workspace store.
pub struct WordFilterIndex;

impl PerFileIndex for WordFilterIndex {
    const TABLE: Table = Table::WordIndex;
    /// 3 includes the identifiers of short Kotlin string-template entries.
    /// 4 includes the functions Kotlin operators call by convention.
    /// 5 includes those that `for`, `by`, destructuring and calls call.
    /// 6 includes Java Unicode currency, connector, letter-number, and
    /// combining-mark identifiers.
    const FORMAT_VERSION: u32 = 6;
    type Value = WordFilter;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<WordFilter> {
        file_word_filter(db, file)
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    /// REQ-1315: the filter accepts every identifier the file spells,
    /// backticked and soft-keyword names included.
    #[test]
    fn the_filter_never_omits_a_word() {
        let (db, file) =
            TestDb::single_kotlin("class A(val value: Int) { fun `odd name`() = value }");
        let filter = file_word_filter(db.db(), file);
        for word in ["A", "value", "Int", "odd name", "class", "fun"] {
            assert!(filter.may_contain(word), "{word} must be accepted");
        }
    }

    /// REQ-1315: a Kotlin file refers to a function through its operator, so
    /// the filter accepts the function's name, and a Java file doesn't.
    #[test]
    fn a_kotlin_operator_spells_the_functions_it_calls() {
        let (db, file) = TestDb::single_kotlin("fun f(a: A, b: A) { a += b; a[1]; a !in b }");
        let filter = file_word_filter(db.db(), file);
        for word in ["plus", "plusAssign", "get", "set", "contains"] {
            assert!(filter.may_contain(word), "{word} must be accepted");
        }
        let java = "class A { int f(int[] a) { a[0] += 1; return a[1]; } }";
        let (db, file) = TestDb::single_java(java);
        assert!(!file_word_filter(db.db(), file).may_contain("plusAssign"));
    }

    /// REQ-1315: a `for` loop, a delegate, a destructuring declaration and a
    /// call of a value name no function they call.
    #[test]
    fn a_kotlin_construct_spells_the_functions_it_calls() {
        let cases: [(&str, &[&str]); 6] = [
            (
                "fun f(b: B) { for (e in b) {} }",
                &["iterator", "hasNext", "next"],
            ),
            ("val x by d", &["getValue", "setValue", "provideDelegate"]),
            (
                "fun f(p: P) { val (a, b) = p }",
                &["component1", "component12"],
            ),
            ("fun f(l: L) { for ((a, b) in l) {} }", &["component2"]),
            ("val g = { x: Int, (a, b): P -> a }", &["component1"]),
            ("fun f(g: G) = g()", &["invoke"]),
        ];
        for (source, names) in cases {
            let (db, file) = TestDb::single_kotlin(source);
            for name in names {
                let names = [smol_str::SmolStr::new(name)];
                assert!(may_spell(db.db(), file, &names), "{source}: {name}");
            }
        }
        let (db, file) = TestDb::single_java("class A { void f() { for (;;) {} } }");
        for name in ["iterator", "component1", "invoke"] {
            let names = [smol_str::SmolStr::new(name)];
            assert!(!may_spell(db.db(), file, &names), "{name}");
        }
    }

    /// A filter of a few hundred words rejects all but about one in a
    /// hundred words it doesn't hold.
    #[test]
    fn the_filter_rejects_most_absent_words() {
        let present: Vec<String> = (0..300).map(|i| format!("present{i}")).collect();
        let filter = WordFilter::new(present.iter().map(String::as_str));
        assert!(present.iter().all(|w| filter.may_contain(w)));
        let accepted = (0..10_000)
            .filter(|i| filter.may_contain(&format!("absent{i}")))
            .count();
        assert!(accepted < 300, "{accepted} of 10000 absent words accepted");
    }

    /// ADR-0452: a warm start reads the stored filter of an unchanged file,
    /// which equals the one a cold start builds.
    #[test]
    fn a_stored_filter_serves_the_unchanged_file() {
        use vlie_core::{ContentHash, FileId};
        use vlie_salsa::{AvailabilityLevel, Language, VlieDatabase};

        let text = "package p; class A { int size; }";
        let file = |db: &VlieDatabase| {
            SourceFile::new(
                db,
                FileId::new(1),
                vlie_salsa::SourceText::from(text),
                ContentHash::of(text),
                Language::Java,
                "p/A.java".into(),
            )
        };
        let dir = tempfile::tempdir().unwrap();
        let store = vlie_item_tree::persist::CheckoutStore::new(
            vlie_store::Store::shared(dir.path()).unwrap(),
            dir.path(),
        );
        let indexes = [vlie_item_tree::persist::erased::<WordFilterIndex>()];

        let mut cold = VlieDatabase::new();
        cold.set_availability(AvailabilityLevel::FullyParsed);
        let a = file(&cold);
        let expected = file_word_filter(&cold, a);
        assert_eq!(
            vlie_item_tree::persist::persist(&cold, &store, &[a], &indexes).unwrap(),
            1
        );

        let mut warm = VlieDatabase::new();
        warm.set_availability(AvailabilityLevel::FullyParsed);
        let a = file(&warm);
        assert_eq!(
            vlie_item_tree::persist::load(&mut warm, &store, &[a], &indexes),
            1
        );
        let stored = vlie_item_tree::persist::stored::<WordFilterIndex>(&warm, a);
        assert_eq!(stored.as_deref(), Some(&*expected));
        assert_eq!(file_word_filter(&warm, a), expected);
    }

    #[test]
    fn shared_word_filter_is_reused_across_databases_and_invalidated_on_edit() {
        use std::any::Any;
        use std::sync::OnceLock;

        use salsa::Setter as _;
        use vlie_core::{ContentHash, FileId};
        use vlie_salsa::{Language, SharedArtifacts, SharedContent, SourceFile, VlieDatabase};

        #[derive(Default)]
        struct Slot {
            word_filter: OnceLock<Arc<dyn Any + Send + Sync>>,
        }
        impl SharedArtifacts for Slot {
            fn item_tree(&self, _module_info: bool) -> Option<Arc<dyn Any + Send + Sync>> {
                None
            }
            fn set_item_tree(&self, _module_info: bool, _tree: Arc<dyn Any + Send + Sync>) {}
            fn word_filter(&self) -> Option<Arc<dyn Any + Send + Sync>> {
                self.word_filter.get().map(Arc::clone)
            }
            fn set_word_filter(&self, filter: Arc<dyn Any + Send + Sync>) {
                drop(self.word_filter.set(filter));
            }
        }

        let text: Arc<str> = Arc::from("class Alpha { void targetMethod() {} }");
        let hash = ContentHash::of(&text);
        let slot: Arc<dyn SharedArtifacts> = Arc::new(Slot::default());
        let shared = SharedContent {
            content_hash: hash,
            language: Language::Java,
            artifacts: Arc::clone(&slot),
        };

        let mut db_a = VlieDatabase::new();
        let file_a = SourceFile::builder(
            FileId::new(0),
            vlie_salsa::SourceText::Loaded(Arc::clone(&text)),
            hash,
            Language::Java,
            smol_str::SmolStr::new("Alpha.java"),
        )
        .shared(Some(shared.clone()))
        .new(&db_a);
        db_a.insert_file(FileId::new(0), file_a);

        let filter_a = file_word_filter(&db_a, file_a);
        assert!(filter_a.may_contain("targetMethod"));

        let mut db_b = VlieDatabase::new();
        let file_b = SourceFile::builder(
            FileId::new(1),
            vlie_salsa::SourceText::Loaded(Arc::clone(&text)),
            hash,
            Language::Java,
            smol_str::SmolStr::new("Alpha.java"),
        )
        .shared(Some(shared))
        .new(&db_b);
        db_b.insert_file(FileId::new(1), file_b);

        let filter_b = file_word_filter(&db_b, file_b);
        assert!(Arc::ptr_eq(&filter_a, &filter_b));

        // Mutating file_b invalidates the shared cache for db_b without affecting db_a.
        let edited: Arc<str> = Arc::from("class Alpha { void renamedOnly() {} }");
        file_b
            .set_text(&mut db_b)
            .to(vlie_salsa::SourceText::Loaded(Arc::clone(&edited)));
        file_b
            .set_content_hash(&mut db_b)
            .to(ContentHash::of(&edited));
        let filter_b2 = file_word_filter(&db_b, file_b);
        assert!(!Arc::ptr_eq(&filter_a, &filter_b2));
        assert!(filter_b2.may_contain("renamedOnly"));
        assert!(!filter_b2.may_contain("targetMethod"));
        assert!(file_word_filter(&db_a, file_a).may_contain("targetMethod"));
    }

    #[test]
    fn shared_word_filter_cache_hit_after_persisted_attach_does_not_violate_backdate() {
        use std::any::Any;
        use std::sync::OnceLock;

        use vlie_core::{ContentHash, FileId};
        use vlie_item_tree::persist::{CheckoutStore, TypeIndexPersist, erased, load, persist};
        use vlie_salsa::{Language, SharedArtifacts, SharedContent, SourceFile, VlieDatabase};
        use vlie_store::Store;

        #[derive(Default)]
        struct Slot {
            word_filter: OnceLock<Arc<dyn Any + Send + Sync>>,
        }
        impl SharedArtifacts for Slot {
            fn item_tree(&self, _module_info: bool) -> Option<Arc<dyn Any + Send + Sync>> {
                None
            }
            fn set_item_tree(&self, _module_info: bool, _tree: Arc<dyn Any + Send + Sync>) {}
            fn word_filter(&self) -> Option<Arc<dyn Any + Send + Sync>> {
                self.word_filter.get().map(Arc::clone)
            }
            fn set_word_filter(&self, filter: Arc<dyn Any + Send + Sync>) {
                drop(self.word_filter.set(filter));
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let store = CheckoutStore::new(Store::shared(dir.path()).unwrap(), dir.path());
        let type_only = [erased::<TypeIndexPersist>()];
        let both = [erased::<TypeIndexPersist>(), erased::<WordFilterIndex>()];
        let text: Arc<str> = Arc::from("class Alpha { void targetMethod() {} }");
        let hash = ContentHash::of(&text);

        let mut cold = VlieDatabase::new();
        let cold_file = SourceFile::builder(
            FileId::new(0),
            vlie_salsa::SourceText::Loaded(Arc::clone(&text)),
            hash,
            Language::Java,
            smol_str::SmolStr::new("Alpha.java"),
        )
        .new(&cold);
        cold.insert_file(FileId::new(0), cold_file);
        assert_eq!(persist(&cold, &store, &[cold_file], &both).unwrap(), 2);

        let mut db = VlieDatabase::new();
        let file = SourceFile::builder(
            FileId::new(0),
            vlie_salsa::SourceText::Loaded(Arc::clone(&text)),
            hash,
            Language::Java,
            smol_str::SmolStr::new("Alpha.java"),
        )
        .shared(Some(SharedContent {
            content_hash: hash,
            language: Language::Java,
            artifacts: Arc::new(Slot::default()),
        }))
        .new(&db);
        db.insert_file(FileId::new(0), file);

        // Attach an unrelated table first so `file.persisted` has a newer
        // revision than `file.shared`, then populate the shared `OnceLock`.
        assert_eq!(load(&mut db, &store, &[file], &type_only), 1);
        assert!(file_word_filter(&db, file).may_contain("targetMethod"));

        // Updating `file.persisted` triggers re-execution of `file_word_filter`,
        // which now hits the populated `OnceLock` and must not backdate.
        assert_eq!(load(&mut db, &store, &[file], &both), 1);
        assert!(file_word_filter(&db, file).may_contain("targetMethod"));
        assert!(may_spell(
            &db,
            file,
            &[smol_str::SmolStr::new("targetMethod")]
        ));
    }

    /// A file with many identifiers gets a larger filter, so its false
    /// positive rate stays near the small file's.
    #[test]
    fn a_large_file_gets_a_larger_filter() {
        let words: Vec<String> = (0..5_000).map(|i| format!("w{i}")).collect();
        let filter = WordFilter::new(words.iter().map(String::as_str));
        assert!(filter.bits.len() * 64 >= 5_000 * BITS_PER_WORD);
        let accepted = (0..10_000)
            .filter(|i| filter.may_contain(&format!("absent{i}")))
            .count();
        assert!(accepted < 300, "{accepted} of 10000 absent words accepted");
    }

    #[test]
    fn corrupted_empty_word_filter_does_not_panic_and_matches_conservatively() {
        let empty = WordFilter { bits: Box::new([]) };
        assert!(empty.may_contain("anything"));
        let non_pow2 = WordFilter {
            bits: Box::new([0, 0, 0]),
        };
        assert!(non_pow2.may_contain("anything"));
    }

    #[test]
    fn backticked_digit_identifier_is_included_in_word_filter() {
        let (db, file) = TestDb::single_kotlin("class A { fun `123`() {} fun `1st test`() {} }");
        let filter = file_word_filter(db.db(), file);
        assert!(filter.may_contain("123"), "`123` must be accepted");
        assert!(
            filter.may_contain("1st test"),
            "`1st test` must be accepted"
        );
    }

    #[test]
    fn java_unicode_currency_connector_letter_number_and_combining_identifiers_are_accepted() {
        let names = [
            "$dollar",
            "€euro",
            "£pound",
            "¥yen",
            "‿connector",
            "Ⅰroman",
            "a\u{0301}comb",
        ];
        for name in names {
            assert_eq!(
                spelled_name(SyntaxKind::IDENT, name),
                Some(name),
                "spelled_name must accept Java identifier {name:?}"
            );
            assert_eq!(
                spelled_name(SyntaxKind::WHITESPACE, name),
                Some(name),
                "is_java_identifier fallback must accept {name:?}"
            );
        }
        let java_source = "class A { int $dollar; int €euro; int £pound; int ¥yen; int ‿connector; int Ⅰroman; int a\u{0301}comb; }";
        let (db, file) = TestDb::single_java(java_source);
        let filter = file_word_filter(db.db(), file);
        for name in names {
            assert!(
                filter.may_contain(name),
                "word filter must accept Java identifier {name:?}"
            );
            assert!(
                may_spell(db.db(), file, &[smol_str::SmolStr::new(name)]),
                "may_spell must accept Java identifier {name:?}"
            );
        }
    }
}
