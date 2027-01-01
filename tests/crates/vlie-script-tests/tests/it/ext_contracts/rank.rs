// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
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
}
