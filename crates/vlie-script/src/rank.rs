// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared local lexical ranking for documentation.

use rustc_hash::{FxHashMap, FxHashSet};

/// English articles, pronouns, determiners, conjunctions, prepositions,
/// auxiliaries, interrogatives and other high-frequency grammatical words.
fn common_word(word: &str) -> bool {
    matches!(
        word,
        "a" | "about"
            | "above"
            | "across"
            | "after"
            | "again"
            | "against"
            | "all"
            | "along"
            | "alongside"
            | "already"
            | "also"
            | "although"
            | "am"
            | "amid"
            | "amidst"
            | "among"
            | "amongst"
            | "another"
            | "an"
            | "and"
            | "any"
            | "anybody"
            | "anyone"
            | "anything"
            | "anywhere"
            | "are"
            | "around"
            | "as"
            | "at"
            | "away"
            | "be"
            | "because"
            | "been"
            | "before"
            | "being"
            | "below"
            | "beneath"
            | "beside"
            | "besides"
            | "between"
            | "both"
            | "but"
            | "by"
            | "can"
            | "cannot"
            | "could"
            | "concerning"
            | "despite"
            | "did"
            | "do"
            | "does"
            | "doing"
            | "done"
            | "down"
            | "during"
            | "each"
            | "either"
            | "else"
            | "enough"
            | "even"
            | "ever"
            | "except"
            | "excluding"
            | "every"
            | "everybody"
            | "everyone"
            | "everything"
            | "everywhere"
            | "few"
            | "for"
            | "from"
            | "further"
            | "had"
            | "has"
            | "have"
            | "having"
            | "he"
            | "her"
            | "here"
            | "hers"
            | "herself"
            | "him"
            | "himself"
            | "his"
            | "how"
            | "however"
            | "i"
            | "if"
            | "in"
            | "including"
            | "inside"
            | "into"
            | "is"
            | "it"
            | "its"
            | "itself"
            | "just"
            | "least"
            | "less"
            | "like"
            | "many"
            | "may"
            | "me"
            | "might"
            | "more"
            | "most"
            | "much"
            | "must"
            | "my"
            | "myself"
            | "near"
            | "neither"
            | "never"
            | "no"
            | "nobody"
            | "none"
            | "nor"
            | "not"
            | "nothing"
            | "now"
            | "nowhere"
            | "of"
            | "off"
            | "often"
            | "on"
            | "once"
            | "one"
            | "only"
            | "onto"
            | "or"
            | "other"
            | "otherwise"
            | "opposite"
            | "our"
            | "ours"
            | "ourselves"
            | "out"
            | "outside"
            | "over"
            | "own"
            | "per"
            | "please"
            | "rather"
            | "regarding"
            | "same"
            | "shall"
            | "she"
            | "should"
            | "since"
            | "save"
            | "so"
            | "some"
            | "somebody"
            | "someone"
            | "something"
            | "sometimes"
            | "somewhere"
            | "still"
            | "such"
            | "than"
            | "that"
            | "the"
            | "their"
            | "theirs"
            | "them"
            | "themselves"
            | "then"
            | "there"
            | "therefore"
            | "these"
            | "they"
            | "this"
            | "those"
            | "though"
            | "through"
            | "throughout"
            | "thus"
            | "till"
            | "to"
            | "together"
            | "too"
            | "toward"
            | "towards"
            | "under"
            | "unless"
            | "until"
            | "up"
            | "upon"
            | "use"
            | "used"
            | "using"
            | "very"
            | "via"
            | "was"
            | "we"
            | "well"
            | "were"
            | "what"
            | "whatever"
            | "when"
            | "whenever"
            | "where"
            | "whereas"
            | "wherever"
            | "whether"
            | "which"
            | "whichever"
            | "while"
            | "who"
            | "whoever"
            | "whom"
            | "whose"
            | "why"
            | "will"
            | "with"
            | "within"
            | "without"
            | "would"
            | "yet"
            | "you"
            | "your"
            | "yours"
            | "yourself"
            | "yourselves"
            | "s"
            | "t"
            | "re"
            | "ve"
            | "ll"
            | "d"
            | "m"
            | "aren"
            | "couldn"
            | "didn"
            | "doesn"
            | "don"
            | "hadn"
            | "hasn"
            | "haven"
            | "isn"
            | "mightn"
            | "mustn"
            | "needn"
            | "shan"
            | "shouldn"
            | "wasn"
            | "weren"
            | "won"
            | "wouldn"
    )
}

fn terms(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut previous = ' ';
    for ch in text.chars().chain([' ']) {
        if !ch.is_alphanumeric() || (previous.is_lowercase() && ch.is_uppercase()) {
            if !word.is_empty() && !common_word(&word) {
                words.push(std::mem::take(&mut word));
            }
            word.clear();
        }
        if ch.is_alphanumeric() {
            word.extend(ch.to_lowercase());
        }
        previous = ch;
    }
    words
}

struct Document {
    name: String,
    counts: FxHashMap<String, [f64; 2]>,
    length: f64,
}

/// One indexed entry. Context can be shared across sections of a skill.
pub(crate) struct Entry<'a> {
    pub(crate) name: &'a str,
    pub(crate) context: &'a str,
    pub(crate) title: &'a str,
    pub(crate) body: &'a str,
}

/// A BM25 index with weighted, independently normalized term frequencies.
pub(crate) struct Index {
    documents: Vec<Document>,
    frequency: FxHashMap<String, usize>,
    average: f64,
}

impl Index {
    /// Builds an index from names, weighted titles and bodies.
    pub(crate) fn new<'a>(entries: impl IntoIterator<Item = Entry<'a>>) -> Self {
        let mut frequency = FxHashMap::default();
        let mut documents = Vec::new();
        for Entry {
            name,
            context,
            title,
            body,
        } in entries
        {
            let mut counts = FxHashMap::default();
            let body = terms(body);
            let title = terms(title);
            let length = (body.len() + title.len()) as f64;
            for (words, field, weight) in
                [(body, 0, 1.0), (title, 0, 4.0), (terms(context), 1, 4.0)]
            {
                for term in words {
                    counts.entry(term).or_insert([0.0; 2])[field] += weight;
                }
            }
            for term in counts.keys() {
                *frequency.entry(term.to_owned()).or_insert(0) += 1;
            }
            documents.push(Document {
                name: name.to_owned(),
                counts,
                length,
            });
        }
        let average =
            documents.iter().map(|doc| doc.length).sum::<f64>() / (documents.len().max(1) as f64);
        Self {
            documents,
            frequency,
            average,
        }
    }

    /// Positive matches, ordered by score then name. Scores are rounded to
    /// six decimal places to remove platform-level floating point noise.
    pub(crate) fn search(&self, query: &str) -> Vec<(usize, f64)> {
        let mut query: Vec<_> = terms(query)
            .into_iter()
            .collect::<FxHashSet<_>>()
            .into_iter()
            .collect();
        query.sort_unstable();
        let mut matches = Vec::new();
        for (index, doc) in self.documents.iter().enumerate() {
            let mut score = 0.0;
            let mut covered = 0;
            for term in &query {
                let Some(&[local, context]) = doc.counts.get(term) else {
                    continue;
                };
                covered += 1;
                let frequency = self.frequency[term] as f64;
                let idf = (1.0
                    + (self.documents.len() as f64 - frequency + 0.5) / (frequency + 0.5))
                    .ln();
                let norm = 1.2 * (0.25 + 0.75 * doc.length / self.average.max(1.0));
                // Normalize the shared skill metadata separately, so a short
                // section does not outrank a relevant longer section merely
                // because both contain the same metadata.
                score += idf * (local * 2.2 / (local + norm) + context * 2.2 / (context + 1.2));
            }
            if score > 0.0 {
                // A long prompt with a single coincidental word should rank
                // below one whose content words describe the same section.
                let coverage = f64::from(covered) / query.len() as f64;
                score *= coverage.powi(3);
                matches.push((index, (score * 1_000_000.0).round() / 1_000_000.0));
            }
        }
        matches.sort_by(|(a, x), (b, y)| {
            y.total_cmp(x)
                .then_with(|| self.documents[*a].name.cmp(&self.documents[*b].name))
        });
        matches
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_identifiers_discards_stop_words_and_breaks_ties_by_name() {
        let index = Index::new([
            Entry {
                name: "z",
                context: "",
                title: "renameSymbol vlie_eval",
                body: "",
            },
            Entry {
                name: "a",
                context: "",
                title: "renameSymbol vlie_eval",
                body: "",
            },
            Entry {
                name: "b",
                context: "",
                title: "other",
                body: "rename symbol vlie eval",
            },
        ]);
        assert_eq!(index.search("the and of"), vec![]);
        assert!(
            index
                .search(concat!(
                    "if there is no not have where why who we about any all ",
                    "but will was has up so then"
                ))
                .is_empty()
        );
        assert_eq!(
            index.search("renameSymbol vlie_eval"),
            index.search("rename symbol vlie eval")
        );
        let hits = index.search("rename symbol");
        assert_eq!(
            hits.iter().map(|(index, _)| *index).collect::<Vec<_>>(),
            [1, 0, 2]
        );
        assert_eq!(hits[0].1, hits[1].1);
        assert!(hits[1].1 > hits[2].1);
    }
}
