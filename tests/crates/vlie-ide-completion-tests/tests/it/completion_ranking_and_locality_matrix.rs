// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `ranking.rs`: SPC-0300 locality band invariants (`Scope` >
//! `Member` > `Near` > `Remote`), within-band scoring hierarchy, type-position
//! proximity tiers, and `rank_candidates` stress/edge cases.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::items::simple_item;
use vlie_ide_completion::completion::ranking::{GATHERED, rank_candidates};
use vlie_ide_completion::completion::{CompletionItem, CompletionKind, Completions, completion};
use vlie_salsa::TestDb;

fn labels(found: &Completions) -> Vec<&str> {
    found.items.iter().map(|i| i.label.as_str()).collect()
}

fn at_cursor(language: Language, others: &[(Language, &str)], text: &str) -> Completions {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    for &(lang, src) in others {
        db.add_file_lang(src, lang);
    }
    let file = db.add_file_lang(&cleaned, language).0;
    db.seal_workspace();
    completion(db.db(), file, offset)
}

fn item_named<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
    found
        .items
        .iter()
        .find(|i| i.label == label)
        .unwrap_or_else(|| panic!("expected {label:?} in {:?}", labels(found)))
}

#[test]
fn locality_bands_strictly_order_scope_above_member_above_near_above_remote() {
    let remote_file = "package remote;\npublic class ItemRemote {}";
    let near_file = "package app;\npublic class ItemNear {}";
    let text = "package app;\n\
        class Host {\n\
            int itemMember;\n\
            void f() {\n\
                int itemLocal = 1;\n\
                item|\n\
            }\n\
        }";
    let found = at_cursor(Java, &[(Java, remote_file), (Java, near_file)], text);

    let local = item_named(&found, "itemLocal");
    let member = item_named(&found, "itemMember");
    let near = item_named(&found, "ItemNear");
    let remote = item_named(&found, "ItemRemote");

    assert!(
        local.score > member.score,
        "Scope ({}) > Member ({})",
        local.score,
        member.score
    );
    assert!(
        member.score > near.score,
        "Member ({}) > Near ({})",
        member.score,
        near.score
    );
    assert!(
        near.score > remote.score,
        "Near ({}) > Remote ({})",
        near.score,
        remote.score
    );
}

#[test]
fn scope_locality_outranks_member_even_when_member_matches_expected_type() {
    let text = "class Token {}\n\
        class Host {\n\
            Token itemMember;\n\
            void f() {\n\
                int itemLocal = 1;\n\
                Token t = item|;\n\
            }\n\
        }";
    let found = at_cursor(Java, &[], text);
    let local = item_named(&found, "itemLocal");
    let member = item_named(&found, "itemMember");
    assert!(
        local.score > member.score,
        "Scope local ({}) must still outrank Member field with +100 expected type ({})",
        local.score,
        member.score
    );
}

#[test]
fn type_position_ranks_same_file_above_imported_above_same_package_above_remote() {
    let imported = "package imp;\npublic class ItemImported {}";
    let same_pkg = "package app;\npublic class ItemSamePkg {}";
    let remote = "package rem;\npublic class ItemRemote {}";
    let current = "package app;\n\
        import imp.ItemImported;\n\
        class ItemSameFile {}\n\
        class Host { Item| x; }";
    let found = at_cursor(
        Java,
        &[(Java, imported), (Java, same_pkg), (Java, remote)],
        current,
    );

    let same_file = item_named(&found, "ItemSameFile");
    let imp = item_named(&found, "ItemImported");
    let pkg = item_named(&found, "ItemSamePkg");
    let rem = item_named(&found, "ItemRemote");

    assert!(
        same_file.score > imp.score,
        "same file ({}) > imported ({})",
        same_file.score,
        imp.score
    );
    assert!(
        imp.score > pkg.score,
        "imported ({}) > same pkg ({})",
        imp.score,
        pkg.score
    );
    assert!(
        pkg.score > rem.score,
        "same pkg ({}) > remote ({})",
        pkg.score,
        rem.score
    );
}

#[test]
fn within_member_band_prefix_and_camel_case_and_subsequence_order_cleanly() {
    let text = "class Host {\n\
        int map;\n\
        int mapEntry;\n\
        int MapUpper;\n\
        int myAwesomePool;\n\
        int mxaxpx;\n\
        void f() { this.map| }\n\
    }";
    let found = at_cursor(Java, &[], text);
    let exact = item_named(&found, "map");
    let prefix = item_named(&found, "mapEntry");
    let ci_prefix = item_named(&found, "MapUpper");
    let subseq = item_named(&found, "mxaxpx");

    assert!(exact.score > prefix.score);
    assert!(prefix.score > ci_prefix.score);
    assert!(ci_prefix.score > subseq.score);

    // CamelCase check with uppercase query `MAP`.
    let camel_text = text.replace("this.map|", "this.MAP|");
    let found_camel = at_cursor(Java, &[], &camel_text);
    let camel = item_named(&found_camel, "myAwesomePool");
    let subseq_upper = item_named(&found_camel, "mxaxpx");
    assert!(
        camel.score > subseq_upper.score,
        "camelCase ({}) must outscore subsequence ({})",
        camel.score,
        subseq_upper.score
    );
}

#[test]
fn kotlin_locality_bands_order_scope_member_near_and_remote() {
    let remote = "package remote\nclass ItemRemote";
    let near = "package app\nclass ItemNear";
    let current = "package app\n\
        class Host {\n\
            val itemMember: Int = 1\n\
            fun f() {\n\
                val itemLocal = 2\n\
                item|\n\
            }\n\
        }";
    let found = at_cursor(Kotlin, &[(Kotlin, remote), (Kotlin, near)], current);
    let local = item_named(&found, "itemLocal");
    let member = item_named(&found, "itemMember");
    let near_item = item_named(&found, "ItemNear");
    let remote_item = item_named(&found, "ItemRemote");

    assert!(local.score > member.score);
    assert!(member.score > near_item.score);
    assert!(near_item.score > remote_item.score);
}

#[test]
fn rank_candidates_handles_empty_input_and_preserves_keywords_past_gathered_cap() {
    let (req_empty, rest_empty) = rank_candidates(Vec::new(), true, true);
    assert!(req_empty.is_empty());
    assert!(rest_empty.is_empty());

    // 1,200 high-scored non-keyword items plus 3 low-scored Kotlin statement keywords.
    let mut gathered: Vec<CompletionItem> = (0..(GATHERED + 200))
        .map(|n| CompletionItem {
            score: 500 + (n as i32),
            ..simple_item(format!("Type{n:04}"), CompletionKind::Class)
        })
        .collect();
    for kw in ["val", "when", "return"] {
        gathered.push(CompletionItem {
            score: -10,
            ..simple_item(kw.to_owned(), CompletionKind::Keyword)
        });
    }

    let (required, rest) = rank_candidates(gathered, true, true);
    let req_names: Vec<&str> = required.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(req_names, ["return", "val", "when"]);
    assert_eq!(required.len() + rest.len(), GATHERED);
}

#[test]
fn rank_candidates_deduplicates_before_counting_toward_gathered_limit() {
    // 1,500 items that are all duplicates of 5 distinct items -> only 5 returned.
    let mut gathered = Vec::new();
    for rep in 0..300 {
        for idx in 0..5 {
            gathered.push(CompletionItem {
                score: rep,
                ..simple_item(format!("Dup{idx}"), CompletionKind::Class)
            });
        }
    }
    let (required, rest) = rank_candidates(gathered, false, false);
    assert!(required.is_empty());
    assert_eq!(rest.len(), 5);
    assert!(rest.iter().all(|i| i.score == 299));
}
