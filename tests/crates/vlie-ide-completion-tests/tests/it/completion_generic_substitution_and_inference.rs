// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for generic substitution, bounded type parameters, smart casts,
//! and expected-type propagation across `receiver.rs`, `members.rs`,
//! `expected.rs`, and `unlowered/chain.rs`.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::{CompletionItem, Completions, completion};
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

fn first_label(found: &Completions) -> &str {
    found
        .items
        .first()
        .map(|i| i.label.as_str())
        .unwrap_or_else(|| panic!("expected at least one completion item"))
}

fn item_named<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
    found
        .items
        .iter()
        .find(|i| i.label == label)
        .unwrap_or_else(|| panic!("expected {label:?} in {:?}", labels(found)))
}

#[test]
fn generic_subclass_override_deduplicates_substituted_parameter_type() {
    let java = "class Token {}\n\
        class Box<T> {\n\
            void accept(T value) {}\n\
            void other(int n) {}\n\
        }\n\
        class TokenBox extends Box<Token> {\n\
            @Override\n\
            void accept(Token value) {}\n\
            void f() { this.| }\n\
        }";
    let found = at_cursor(Java, &[], java);
    assert_eq!(
        labels(&found).iter().filter(|&&l| l == "accept").count(),
        1,
        "substituted override accept(Token) must deduplicate Box<T>.accept(T): {:?}",
        labels(&found)
    );
    assert!(labels(&found).contains(&"other"));
}

#[test]
fn generic_field_in_unlowered_chain_substitutes_type_argument() {
    let java = "class Leaf { void leafAction() {} }\n\
        class Box<T> { T value; }\n\
        class Host {\n\
            int x;\n\
            void f(Box<Leaf> box) {\n\
                box.value.|\n\
                this.x = 1;\n\
            }\n\
        }";
    let found = at_cursor(Java, &[], java);
    assert!(
        labels(&found).contains(&"leafAction"),
        "box.value. on Box<Leaf> in unlowered chain must resolve Leaf: {:?}",
        labels(&found)
    );

    let kotlin = "class Leaf { fun leafAction() {} }\n\
        class Box<T>(val value: T)\n\
        fun f(box: Box<Leaf>) {\n\
            box.value.|\n\
            super.toString()\n\
        }";
    let found_kt = at_cursor(Kotlin, &[], kotlin);
    assert!(
        labels(&found_kt).contains(&"leafAction"),
        "Kotlin box.value. on Box<Leaf> in unlowered chain must resolve Leaf: {:?}",
        labels(&found_kt)
    );
}

#[test]
fn kotlin_bounded_type_parameter_offers_all_bound_members() {
    let text = "interface Readable { fun readData(): Int }\n\
        interface Writable { fun writeData(v: Int) }\n\
        fun <T> transfer(item: T) where T : Readable, T : Writable {\n\
            item.|\n\
        }";
    let found = at_cursor(Kotlin, &[], text);
    let names = labels(&found);
    assert!(names.contains(&"readData"), "{names:?}");
    assert!(names.contains(&"writeData"), "{names:?}");
}

#[test]
fn kotlin_unbounded_type_parameter_offers_any_members() {
    let kt_any = "package kotlin\nopen class Any { open fun anyOp(): Int = 0 }";
    let text = "fun <T> inspect(item: T) { item.| }";
    let found = at_cursor(Kotlin, &[(Kotlin, kt_any)], text);
    assert!(
        labels(&found).contains(&"anyOp"),
        "unbounded type parameter must fall back to Any: {:?}",
        labels(&found)
    );
}

#[test]
fn kotlin_smart_cast_and_intersection_offer_narrowed_type_members() {
    let single = "open class Base { fun baseOp() {} }\n\
        class Sub : Base() { fun subOp() {} }\n\
        fun f(x: Base) {\n\
            if (x is Sub) {\n\
                x.|\n\
            }\n\
        }";
    let found_single = at_cursor(Kotlin, &[], single);
    let names = labels(&found_single);
    assert!(names.contains(&"baseOp"), "{names:?}");
    assert!(names.contains(&"subOp"), "{names:?}");

    let both = "interface Left { fun leftOp() }\n\
        interface Right { fun rightOp() }\n\
        fun f(x: Any) {\n\
            if (x is Left && x is Right) {\n\
                x.|\n\
            }\n\
        }";
    let found_both = at_cursor(Kotlin, &[], both);
    let both_names = labels(&found_both);
    assert!(both_names.contains(&"leftOp"), "{both_names:?}");
    assert!(both_names.contains(&"rightOp"), "{both_names:?}");
}

#[test]
fn logical_operators_expect_boolean_while_comparisons_do_not() {
    let java_and = "class A {\n\
        void f(int valA, boolean valB) {\n\
            boolean r = valB && val|;\n\
        }\n\
    }";
    assert_eq!(first_label(&at_cursor(Java, &[], java_and)), "valB");

    let java_not = "class A {\n\
        void f(int valA, boolean valB) {\n\
            boolean r = !val|;\n\
        }\n\
    }";
    assert_eq!(first_label(&at_cursor(Java, &[], java_not)), "valB");

    let java_or = "class A {\n\
        void f(int valA, boolean valB) {\n\
            boolean r = valB || val|;\n\
        }\n\
    }";
    assert_eq!(first_label(&at_cursor(Java, &[], java_or)), "valB");

    let kt_bool = "package kotlin\nclass Boolean\nclass Int";
    let kt_not = "fun f(valA: Int, valB: Boolean) {\n\
        val r = !val|\n\
    }";
    assert_eq!(
        first_label(&at_cursor(Kotlin, &[(Kotlin, kt_bool)], kt_not)),
        "valB"
    );

    // Comparison operand does not expect boolean -> valA and valB tie, valA comes first alphabetically.
    let java_cmp = "class A {\n\
        void f(int valA, boolean valB) {\n\
            boolean r = valA >= val|;\n\
        }\n\
    }";
    let found_cmp = at_cursor(Java, &[], java_cmp);
    assert_eq!(
        item_named(&found_cmp, "valA").score,
        item_named(&found_cmp, "valB").score
    );
}

#[test]
fn field_and_property_initializers_expect_declared_type() {
    let java = "class Token {}\n\
        class Host {\n\
            static int valA = 1;\n\
            static Token valB = new Token();\n\
            Token field = val|;\n\
        }";
    assert_eq!(first_label(&at_cursor(Java, &[], java)), "valB");

    let kotlin = "class Token\n\
        class Host(val valA: Int, val valB: Token) {\n\
            val prop: Token = val|\n\
        }";
    assert_eq!(first_label(&at_cursor(Kotlin, &[], kotlin)), "valB");
}

#[test]
fn method_return_statement_expects_declared_return_type_in_java_and_kotlin() {
    let java = "class Token {}\n\
        class Host {\n\
            Token build(int valA, Token valB) {\n\
                return val|;\n\
            }\n\
        }";
    assert_eq!(first_label(&at_cursor(Java, &[], java)), "valB");

    let kotlin = "class Token\n\
        class Host {\n\
            fun build(valA: Int, valB: Token): Token {\n\
                return val|\n\
            }\n\
        }";
    assert_eq!(first_label(&at_cursor(Kotlin, &[], kotlin)), "valB");
}

#[test]
fn expected_type_ranks_matching_subtype_class_in_type_position() {
    let java = "interface Service {}\n\
        class AlphaOther {}\n\
        class BetaService implements Service {}\n\
        class Host {\n\
            void f() {\n\
                Service s = new |;\n\
            }\n\
        }";
    let found = at_cursor(Java, &[], java);
    let beta = item_named(&found, "BetaService");
    let alpha = item_named(&found, "AlphaOther");
    assert!(
        beta.score >= alpha.score + 100,
        "subtype BetaService ({}) must outscore unrelated AlphaOther ({})",
        beta.score,
        alpha.score
    );
}

#[test]
fn expected_type_matches_source_enum_constant_on_enum_receiver() {
    let java = "enum Level { LOW, HIGH }\n\
        class Host {\n\
            static int OTHER = 1;\n\
            void f() {\n\
                Level lv = Level.|;\n\
            }\n\
        }";
    let found = at_cursor(Java, &[], java);
    let low = item_named(&found, "LOW");
    let high = item_named(&found, "HIGH");
    assert!(low.score >= 140, "LOW score={}", low.score);
    assert!(high.score >= 140, "HIGH score={}", high.score);
}

#[test]
fn java_generic_method_receiver_chain_resolves_returned_type() {
    let java = "class Item { void itemOp() {} }\n\
        class Repo<T> { T find() { return null; } }\n\
        class Host {\n\
            void f(Repo<Item> repo) {\n\
                repo.find().|\n\
            }\n\
        }";
    let found = at_cursor(Java, &[], java);
    assert!(
        labels(&found).contains(&"itemOp"),
        "repo.find(). on Repo<Item> must resolve Item: {:?}",
        labels(&found)
    );
}

#[test]
fn kotlin_generic_method_receiver_chain_resolves_returned_type() {
    let kotlin = "class Item { fun itemOp() {} }\n\
        class Repo<T> { fun find(): T = TODO() }\n\
        fun f(repo: Repo<Item>) {\n\
            repo.find().|\n\
        }";
    let found = at_cursor(Kotlin, &[], kotlin);
    assert!(
        labels(&found).contains(&"itemOp"),
        "Kotlin repo.find(). on Repo<Item> must resolve Item: {:?}",
        labels(&found)
    );
}
