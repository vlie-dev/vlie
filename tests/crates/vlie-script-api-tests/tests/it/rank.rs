// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_script_api::rank::{Entry, Index};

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

#[test]
fn ranking_rewards_coverage_and_deduplicates_query_terms() {
    let index = Index::new([
        Entry {
            name: "complete",
            context: "",
            title: "rename call",
            body: "",
        },
        Entry {
            name: "partial",
            context: "",
            title: "rename",
            body: "rename rename rename",
        },
        Entry {
            name: "unrelated",
            context: "banana",
            title: "",
            body: "",
        },
    ]);
    let hits = index.search("rename call");
    assert_eq!(hits.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [0, 1]);
    assert!(hits[0].1 > hits[1].1);
    assert_eq!(index.search("CALL rename rename call"), hits);
    assert_eq!(
        index
            .search("banana")
            .iter()
            .map(|(i, _)| *i)
            .collect::<Vec<_>>(),
        [2]
    );
    assert!(index.search("quasar").is_empty());
}

#[test]
fn ranking_an_empty_or_context_only_catalog_is_finite() {
    assert!(Index::new([]).search("reference").is_empty());
    let index = Index::new([
        Entry {
            name: "context",
            context: "Unicode Refactor",
            title: "",
            body: "",
        },
        Entry {
            name: "empty",
            context: "",
            title: "",
            body: "",
        },
    ]);
    let found = index.search("unicode");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, 0);
    assert!(found[0].1.is_finite() && found[0].1 > 0.0);
}
