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

use std::borrow::Cow;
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
/// false positive rate with `HASHES` hash functions.
const MIN_BITS: usize = 2048;

/// The hash functions each word sets a bit for.
const HASHES: u32 = 4;

/// The bits a filter gives each distinct word, about a 1 % false positive
/// rate at `HASHES` functions, before rounding up to a power of two.
pub const BITS_PER_WORD: usize = 10;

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
    /// Number of bits used by this filter.
    pub fn bit_capacity(&self) -> usize {
        self.bits.len() * 64
    }

    /// The filter of `words`, sized for their count, in steps of a power of
    /// two from 2,048 bits.
    pub fn new<'w>(words: impl IntoIterator<Item = &'w str>) -> Self {
        let distinct: FxHashSet<&'w str> = words.into_iter().collect();
        Self::from_distinct(&distinct)
    }

    fn from_distinct<W: AsRef<str>>(distinct: &FxHashSet<W>) -> Self {
        let wanted = distinct.len().saturating_mul(BITS_PER_WORD).max(MIN_BITS);
        let mut bits = vec![0u64; wanted.next_power_of_two() / 64].into_boxed_slice();
        let len = bits
            .len()
            .checked_mul(64)
            .expect("invariant: Bloom filter bit count fits in usize");
        for word in distinct {
            for bit in positions(word.as_ref(), len) {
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
pub fn words(content: &str, language: vlie_salsa::Language) -> FxHashSet<Cow<'_, str>> {
    let mut words = FxHashSet::default();
    let mut previous = SyntaxKind::WHITESPACE;
    for_each_token(content, language, |kind, text| {
        if let Some(word) = spelled_name(kind, text, language) {
            if filter_word(word.as_ref()) == DESTRUCTURES {
                words.insert(Cow::Borrowed(DESTRUCTURES));
            }
            words.insert(word);
        }
        if language.is_kotlin() {
            for called in called_words(previous, kind, text) {
                words.insert(Cow::Borrowed(called));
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

/// The semantic name a token spells. Java names translate Unicode escapes
/// and omit identifier-ignorable characters; Kotlin names omit backticks and
/// include the identifiers of short template entries.
pub fn spelled_name(
    kind: SyntaxKind,
    text: &str,
    language: vlie_salsa::Language,
) -> Option<Cow<'_, str>> {
    if language == vlie_salsa::Language::Java {
        if kind == SyntaxKind::IDENT
            || kind.is_keyword()
            || matches!(kind, SyntaxKind::BOOL_LITERAL | SyntaxKind::NULL_LITERAL)
            || vlie_core::is_java_identifier(text)
        {
            let name = vlie_parse_queries::lexer::java::java_identifier_name(text);
            return (!name.is_empty()
                && (kind == SyntaxKind::IDENT || vlie_core::is_java_identifier(&name)))
            .then_some(name);
        }
        return None;
    }
    if kind == SyntaxKind::STRING_REF {
        let name = vlie_parse_queries::lexer::kotlin_literal::kotlin_string_ref_name(text);
        return (!name.is_empty()).then_some(Cow::Borrowed(name));
    }
    if let Some(word) = text.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
        return (!word.is_empty()).then_some(Cow::Borrowed(word));
    }
    if kind == SyntaxKind::IDENT && !text.is_empty() {
        return Some(Cow::Borrowed(text));
    }
    vlie_core::is_java_identifier(text).then_some(Cow::Borrowed(text))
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
    /// 7 uses the semantic name of a Java identifier.
    const FORMAT_VERSION: u32 = 7;
    type Value = WordFilter;

    fn current(db: &dyn Db, file: SourceFile) -> Arc<WordFilter> {
        file_word_filter(db, file)
    }
}
