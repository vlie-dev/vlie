// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `completion.rs` and `request.rs`: availability gating,
//! UTF-8 boundary guards, inline suggestions, drop caps, parameter-type
//! recovery, and Kotlin backtick quoting.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language::{self, Java, Kotlin, KotlinScript};
use vlie_ide_completion::completion::items::simple_item;
use vlie_ide_completion::completion::ranking::LIMIT;
use vlie_ide_completion::completion::{
    CompletionItem, CompletionKind, Completions, InlineSuggestion, completion, inline_suggestion,
};
use vlie_ide_tests::test_jar::classpath_of;
use vlie_salsa::AvailabilityLevel::{FullSemantic, FullyParsed, Lexical, OpenFilesParsed};
use vlie_salsa::TestDb;

fn labels(found: &Completions) -> Vec<&str> {
    found.items.iter().map(|i| i.label.as_str()).collect()
}

fn at_cursor(language: Language, text: &str) -> Completions {
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_file_lang(&cleaned, language).0;
    db.seal_workspace();
    completion(db.db(), file, offset)
}

fn at_cursor_with_others(
    language: Language,
    others: &[(Language, &str)],
    text: &str,
) -> Completions {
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
fn lexical_availability_returns_empty_incomplete_across_languages() {
    for (language, text) in [
        (Java, "class A { void f() { int alpha = 1; alp } }"),
        (Kotlin, "class A { fun f() { val alpha = 1\n alp } }"),
        (KotlinScript, "val alpha = 1\nalp"),
    ] {
        let mut db = TestDb::at_availability(Lexical);
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let offset = TextSize::of(&text[..text.find("alp").unwrap() + 3]);
        let found = completion(db.db(), file, offset);
        assert!(found.items.is_empty(), "{language:?}: {:?}", labels(&found));
        assert!(found.incomplete, "{language:?}");
        assert_eq!(found.replace, TextRange::empty(offset), "{language:?}");
    }
}

#[test]
fn non_char_boundary_utf8_offset_returns_empty_list() {
    for (language, text) in [
        (Java, "class A { String s = \"😀\"; void f() {} }"),
        (Kotlin, "class A { val s = \"日本語\"\n fun f() {} }"),
        (Java, "class A { // café\n void f() {} }"),
    ] {
        let non_ascii = text
            .char_indices()
            .find(|(_, c)| c.len_utf8() > 1)
            .expect("fixture must contain multi-byte UTF-8");
        let mid_byte = TextSize::from((non_ascii.0 + 1) as u32);
        for level in [OpenFilesParsed, FullyParsed, FullSemantic] {
            let mut db = TestDb::at_availability(level);
            let file = db.add_file_lang(text, language).0;
            db.seal_workspace();
            let found = completion(db.db(), file, mid_byte);
            assert!(
                found.items.is_empty(),
                "{language:?} {level:?}: {:?}",
                labels(&found)
            );
            assert_eq!(found.replace, TextRange::empty(mid_byte));
            assert_eq!(found.incomplete, level < FullSemantic);
        }
    }
}

#[test]
fn offset_past_end_of_file_is_not_char_boundary_and_returns_empty() {
    for (language, text) in [(Java, "class A {}"), (Kotlin, "class A")] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let past_end = TextSize::from((text.len() + 10) as u32);
        let found = completion(db.db(), file, past_end);
        assert!(found.items.is_empty());
        assert_eq!(found.replace, TextRange::empty(past_end));
        assert!(!found.incomplete);
    }
}

#[test]
fn inline_suggestion_rejects_empty_replace_or_empty_items() {
    let replace = TextRange::new(TextSize::from(4), TextSize::from(7));
    let empty_replace = Completions {
        items: vec![CompletionItem {
            score: 50,
            ..simple_item("alpha".to_owned(), CompletionKind::Variable)
        }],
        replace: TextRange::empty(TextSize::from(4)),
        incomplete: false,
    };
    assert_eq!(inline_suggestion(empty_replace), None);

    let empty_items = Completions {
        items: Vec::new(),
        replace,
        incomplete: false,
    };
    assert_eq!(inline_suggestion(empty_items), None);
}

#[test]
fn inline_suggestion_accepts_unique_clean_match_with_label_or_insert() {
    let replace = TextRange::new(TextSize::from(2), TextSize::from(5));
    let with_label = Completions {
        items: vec![
            CompletionItem {
                score: 90,
                ..simple_item("alpha".to_owned(), CompletionKind::Variable)
            },
            CompletionItem {
                score: 40,
                ..simple_item("alpine".to_owned(), CompletionKind::Variable)
            },
        ],
        replace,
        incomplete: false,
    };
    assert_eq!(
        inline_suggestion(with_label),
        Some(InlineSuggestion {
            replace,
            text: "alpha".to_owned(),
        })
    );

    let with_insert = Completions {
        items: vec![CompletionItem {
            score: 90,
            insert: Some("`when`".to_owned()),
            ..simple_item("when".to_owned(), CompletionKind::Field)
        }],
        replace,
        incomplete: false,
    };
    assert_eq!(
        inline_suggestion(with_insert),
        Some(InlineSuggestion {
            replace,
            text: "`when`".to_owned(),
        })
    );
}

#[test]
fn inline_suggestion_returns_none_on_top_score_tie() {
    let replace = TextRange::new(TextSize::from(2), TextSize::from(5));
    let tied = Completions {
        items: vec![
            CompletionItem {
                score: 80,
                ..simple_item("alpha".to_owned(), CompletionKind::Variable)
            },
            CompletionItem {
                score: 80,
                ..simple_item("alpine".to_owned(), CompletionKind::Variable)
            },
        ],
        replace,
        incomplete: false,
    };
    assert_eq!(inline_suggestion(tied), None);
}

#[test]
fn inline_suggestion_returns_none_when_top_item_requires_import() {
    let replace = TextRange::new(TextSize::from(2), TextSize::from(5));
    let needs_import = Completions {
        items: vec![
            CompletionItem {
                score: 100,
                import: Some(SmolStr::new("p.Alpha")),
                ..simple_item("Alpha".to_owned(), CompletionKind::Class)
            },
            CompletionItem {
                score: 40,
                ..simple_item("alphaLocal".to_owned(), CompletionKind::Variable)
            },
        ],
        replace,
        incomplete: false,
    };
    assert_eq!(inline_suggestion(needs_import), None);
}

#[test]
fn inline_suggestion_skips_postfix_items_with_remove_range() {
    let replace = TextRange::new(TextSize::from(10), TextSize::from(13));
    let postfix = CompletionItem {
        score: 200,
        remove: Some(TextRange::new(TextSize::from(5), TextSize::from(10))),
        insert: Some("x.let {  }".to_owned()),
        ..simple_item("let".to_owned(), CompletionKind::Snippet)
    };
    let clean = CompletionItem {
        score: 50,
        ..simple_item("letter".to_owned(), CompletionKind::Method)
    };
    let found = Completions {
        items: vec![postfix.clone(), clean],
        replace,
        incomplete: false,
    };
    assert_eq!(
        inline_suggestion(found),
        Some(InlineSuggestion {
            replace,
            text: "letter".to_owned(),
        })
    );

    let only_postfix = Completions {
        items: vec![postfix],
        replace,
        incomplete: false,
    };
    assert_eq!(inline_suggestion(only_postfix), None);
}

#[test]
fn inline_suggestion_skips_override_items_with_stub() {
    let base = "abstract class Base { abstract void handleEvent(); }";
    let child = "class Child extends Base {\n    hand|\n}";
    let found = at_cursor_with_others(Java, &[(Java, base)], child);
    let stub_item = found
        .items
        .iter()
        .find(|i| i.stub.is_some() && i.label == "handleEvent")
        .expect("override stub for handleEvent")
        .clone();

    let replace = found.replace;
    assert!(!replace.is_empty());

    let only_stub = Completions {
        items: vec![stub_item.clone()],
        replace,
        incomplete: false,
    };
    assert_eq!(inline_suggestion(only_stub), None);

    let stub_then_clean = Completions {
        items: vec![
            CompletionItem {
                score: 500,
                ..stub_item
            },
            CompletionItem {
                score: 40,
                ..simple_item("handler".to_owned(), CompletionKind::Field)
            },
        ],
        replace,
        incomplete: false,
    };
    assert_eq!(
        inline_suggestion(stub_then_clean),
        Some(InlineSuggestion {
            replace,
            text: "handler".to_owned(),
        })
    );
}

#[test]
fn inline_suggestion_end_to_end_java_and_kotlin() {
    let java = "class A { void f() { int uniqueCounter = 1; int y = uniqueC|; } }";
    let found = at_cursor(Java, java);
    let suggestion = inline_suggestion(found).expect("unique local should suggest");
    assert_eq!(suggestion.text, "uniqueCounter");

    let kotlin = "class A { fun f() { val uniqueCounter = 1\n val y = uniqueC| } }";
    let found = at_cursor(Kotlin, kotlin);
    let suggestion = inline_suggestion(found).expect("unique kotlin local should suggest");
    assert_eq!(suggestion.text, "uniqueCounter");

    // Top candidate needs an import -> inline_suggestion returns None.
    let imported = at_cursor_with_others(
        Java,
        &[(Java, "package q; public class UniqueImportedType {}")],
        "package p; class A { void f() { UniqueImportedT| } }",
    );
    assert_eq!(
        item_named(&imported, "UniqueImportedType")
            .import
            .as_deref(),
        Some("q.UniqueImportedType")
    );
    assert_eq!(inline_suggestion(imported), None);
}

#[test]
fn annotation_drop_cap_stops_after_two_times_limit_and_marks_incomplete() {
    let count = 2 * LIMIT + 25;
    let names: Vec<String> = (0..count).map(|n| format!("z/PlainClass{n:04}")).collect();
    let entries: Vec<&str> = names.iter().map(String::as_str).collect();
    let text = "package p;\n@Plai|\nclass A {}";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_java(&cleaned).0;
    let _jar = classpath_of(&mut db, &entries);
    db.seal_workspace();

    let found = completion(db.db(), file, offset);
    assert!(
        found.incomplete,
        "dropping 2 * LIMIT non-annotation classpath classes must mark list incomplete"
    );
    assert!(
        found.items.is_empty(),
        "none of the plain classes are annotations: {:?}",
        labels(&found)
    );
}

#[test]
fn annotation_drop_cap_still_keeps_workspace_annotations_ranked_first() {
    let count = 2 * LIMIT + 10;
    let names: Vec<String> = (0..count).map(|n| format!("z/MarkClass{n:04}")).collect();
    let entries: Vec<&str> = names.iter().map(String::as_str).collect();
    let text = "package p;\n@interface MarkLocal {}\n@Mark|\nclass A {}";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_java(&cleaned).0;
    let _jar = classpath_of(&mut db, &entries);
    db.seal_workspace();

    let found = completion(db.db(), file, offset);
    assert!(found.incomplete);
    assert!(
        labels(&found).contains(&"MarkLocal"),
        "workspace annotation must survive drop cap: {:?}",
        labels(&found)
    );
}

#[test]
fn java_in_parameter_type_recovery_offers_types_not_locals() {
    let text = "class MyWidget {}\n\
        class Host {\n\
            int myWidgetValue = 1;\n\
            void accept(MyWid|\n\
        }";
    let found = at_cursor(Java, text);
    let names = labels(&found);
    assert!(names.contains(&"MyWidget"), "{names:?}");
    assert!(
        !names.contains(&"myWidgetValue"),
        "parameter type position must not offer fields/locals: {names:?}"
    );
}

#[test]
fn java_second_parameter_type_recovery_offers_types_only() {
    let text = "class TargetType {}\n\
        class Host {\n\
            int targetField = 0;\n\
            void accept(int first, Target|\n\
        }";
    let found = at_cursor(Java, text);
    let names = labels(&found);
    assert!(names.contains(&"TargetType"), "{names:?}");
    assert!(!names.contains(&"targetField"), "{names:?}");
    assert!(!names.contains(&"first"), "{names:?}");
}

#[test]
fn kotlin_in_parameter_type_recovery_offers_types_not_values() {
    let text = "class CustomToken\n\
        class Host {\n\
            val customValue = 1\n\
            fun handle(x: Custom|\n\
        }";
    let found = at_cursor(Kotlin, text);
    let names = labels(&found);
    assert!(names.contains(&"CustomToken"), "{names:?}");
    assert!(!names.contains(&"customValue"), "{names:?}");
}

#[test]
fn kotlin_second_parameter_type_recovery_offers_types_only() {
    let text = "class PayloadType\n\
        class Host {\n\
            val payloadField = 0\n\
            fun send(count: Int, data: Payloa|\n\
        }";
    let found = at_cursor(Kotlin, text);
    let names = labels(&found);
    assert!(names.contains(&"PayloadType"), "{names:?}");
    assert!(!names.contains(&"payloadField"), "{names:?}");
    assert!(!names.contains(&"count"), "{names:?}");
}

#[test]
fn kotlin_quote_name_escapes_java_keyword_members_and_updates_snippet() {
    let java = "package p;\n\
        public class JavaApi {\n\
            public int in;\n\
            public void is(int value) {}\n\
            public void object() {}\n\
        }";
    let kotlin = "package p\n\
        fun use(api: JavaApi) {\n\
            api.|\n\
        }";
    let found = at_cursor_with_others(Kotlin, &[(Java, java)], kotlin);

    let in_field = item_named(&found, "in");
    assert_eq!(in_field.insert.as_deref(), Some("`in`"));
    assert_eq!(in_field.snippet, None);

    let is_method = item_named(&found, "is");
    assert_eq!(is_method.insert.as_deref(), Some("`is`"));
    assert_eq!(is_method.snippet.as_deref(), Some("`is`(${1:value})$0"));

    let obj_method = item_named(&found, "object");
    assert_eq!(obj_method.insert.as_deref(), Some("`object`"));
    assert_eq!(obj_method.snippet.as_deref(), Some("`object`()"));
}

#[test]
fn kotlin_quote_name_leaves_keywords_unquoted() {
    let kotlin = "fun f() {\n    ret|\n}";
    let found = at_cursor(Kotlin, kotlin);
    let ret = item_named(&found, "return");
    assert_eq!(ret.kind, CompletionKind::Keyword);
    assert_eq!(ret.insert, None);
}

#[test]
fn kotlin_quote_name_escapes_backtick_named_kotlin_functions_with_spaces() {
    let kotlin = "class Spec {\n\
        fun `runs cleanly`(count: Int) {}\n\
        fun driver() {\n\
            this.runs|\n\
        }\n\
    }";
    let found = at_cursor(Kotlin, kotlin);
    let item = item_named(&found, "runs cleanly");
    assert_eq!(item.insert.as_deref(), Some("`runs cleanly`"));
    assert_eq!(
        item.snippet.as_deref(),
        Some("`runs cleanly`(${1:count})$0")
    );
}

#[test]
fn kotlin_quote_name_preserves_existing_insert_text_on_clashing_type() {
    let first = "package q\nclass `when`";
    let second = "package r\nclass `when`";
    let user = "package p\nimport q.`when`\nfun f(): whe|";
    let found = at_cursor_with_others(Kotlin, &[(Kotlin, first), (Kotlin, second)], user);
    let clashing = found
        .items
        .iter()
        .find(|i| i.detail.as_deref() == Some("r.when"))
        .expect("clashing type r.when should be offered");
    assert_eq!(clashing.insert.as_deref(), Some("r.`when`"));
    assert_eq!(clashing.import, None);
}

#[test]
fn kotlin_quote_name_preserves_named_argument_insert_text() {
    let kotlin = "fun call(`in`: Int, plain: Int) {}\n\
        fun f() { call(|) }";
    let found = at_cursor(Kotlin, kotlin);
    let param = item_named(&found, "in =");
    assert_eq!(param.kind, CompletionKind::Parameter);
    assert_eq!(param.insert.as_deref(), Some("`in` = "));
}

#[test]
fn java_never_backtick_quotes_members() {
    let java = "class A {\n\
        int when;\n\
        void object() {}\n\
        void f() { this.| }\n\
    }";
    let found = at_cursor(Java, java);
    let when_field = item_named(&found, "when");
    assert_eq!(when_field.insert, None);
    let object_method = item_named(&found, "object");
    assert_eq!(object_method.insert, None);
    assert_eq!(object_method.snippet.as_deref(), Some("object()"));
}
