// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Additional unit tests for `unlowered.rs` and `unlowered/chain.rs`:
//! Kotlin anonymous object `this.`, Kotlin local class `this.`, labeled
//! `this@Outer.` and malformed `this@.` / `super@.`, nested Java
//! `Outer.Mid.this.`, captured variable in unlowered chain, Kotlin safe
//! access in unlowered chain, and unknown variable returning empty.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::{Completions, completion};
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

#[test]
fn unlowered_kotlin_anonymous_object_and_local_class_this_resolve_members() {
    let anon = "open class Base { fun baseOp() {} }\n\
        fun f() {\n\
            val obj = object : Base() {\n\
                fun ownAnonOp() {}\n\
                fun run() {\n\
                    this.|\n\
                }\n\
            }\n\
        }";
    let found_anon = at_cursor(Kotlin, anon);
    let anon_names = labels(&found_anon);
    assert!(anon_names.contains(&"ownAnonOp"), "{anon_names:?}");
    assert!(anon_names.contains(&"baseOp"), "{anon_names:?}");

    let local = "open class Base { fun baseOp() {} }\n\
        fun f() {\n\
            class Local : Base() {\n\
                fun ownLocalOp() {}\n\
                fun run() {\n\
                    this.|\n\
                    super.toString()\n\
                }\n\
            }\n\
        }";
    let found_local = at_cursor(Kotlin, local);
    let local_names = labels(&found_local);
    assert!(local_names.contains(&"ownLocalOp"), "{local_names:?}");
    assert!(local_names.contains(&"baseOp"), "{local_names:?}");
}

#[test]
fn unlowered_kotlin_labeled_this_resolves_outer_class_and_missing_label_returns_empty() {
    let labeled = "class Outer {\n\
        fun outerOnly() {}\n\
        inner class Inner {\n\
            fun innerOnly() {}\n\
            fun f() {\n\
                this@Outer.|\n\
                super.toString()\n\
            }\n\
        }\n\
    }";
    let found = at_cursor(Kotlin, labeled);
    let names = labels(&found);
    assert!(names.contains(&"outerOnly"), "{names:?}");
    assert!(!names.contains(&"innerOnly"), "{names:?}");

    let bad_label = "class Outer {\n\
        fun outerOnly() {}\n\
        fun f() {\n\
            this@Missing.|\n\
            super.toString()\n\
        }\n\
    }";
    let found_bad = at_cursor(Kotlin, bad_label);
    assert!(
        found_bad.items.is_empty(),
        "unknown label in this@Missing. must offer nothing: {:?}",
        labels(&found_bad)
    );

    let bad_super = "open class Base { fun baseOp() {} }\n\
        class Outer : Base() {\n\
            fun f() {\n\
                super@Missing.|\n\
                this.toString()\n\
            }\n\
        }";
    let found_bad_super = at_cursor(Kotlin, bad_super);
    assert!(
        found_bad_super.items.is_empty(),
        "unknown label in super@Missing. must offer nothing: {:?}",
        labels(&found_bad_super)
    );
}

#[test]
fn unlowered_java_nested_outer_mid_this_resolves_target_enclosing_class() {
    let text = "class Outer {\n\
        int outerField;\n\
        class Mid {\n\
            int midField;\n\
            class Inner {\n\
                int innerField;\n\
                void f() {\n\
                    Outer.Mid.this.|\n\
                    this.innerField = 1;\n\
                }\n\
            }\n\
        }\n\
    }";
    let found = at_cursor(Java, text);
    let names = labels(&found);
    assert!(names.contains(&"midField"), "{names:?}");
    assert!(!names.contains(&"innerField"), "{names:?}");
}

#[test]
fn unlowered_chain_resolves_captured_variable_in_lambda_and_local_class() {
    let java = "class Leaf { void leafPing() {} }\n\
        interface Fn { void run(); }\n\
        class Host {\n\
            int x;\n\
            void f(Leaf capturedLeaf) {\n\
                Fn r = () -> {\n\
                    capturedLeaf.|\n\
                    this.x = 1;\n\
                };\n\
            }\n\
        }";
    assert!(
        labels(&at_cursor(Java, java)).contains(&"leafPing"),
        "captured variable in Java lambda unlowered chain must resolve"
    );

    let kotlin = "class Leaf { fun leafPing() {} }\n\
        fun f(capturedLeaf: Leaf) {\n\
            val r = {\n\
                capturedLeaf.|\n\
                super.toString()\n\
            }\n\
        }";
    assert!(
        labels(&at_cursor(Kotlin, kotlin)).contains(&"leafPing"),
        "captured variable in Kotlin lambda unlowered chain must resolve"
    );
}

#[test]
fn unlowered_chain_handles_kotlin_safe_access_and_rejects_unknown_variable() {
    let safe_chain = "class Leaf { fun leafPing() {} }\n\
        class Holder(val leaf: Leaf?)\n\
        fun f(holder: Holder?) {\n\
            holder?.leaf?.|\n\
            super.toString()\n\
        }";
    assert!(
        labels(&at_cursor(Kotlin, safe_chain)).contains(&"leafPing"),
        "Kotlin safe access chain in unlowered fallback must resolve"
    );

    let unknown_var = "class Box { void openBox() {} }\n\
        class Host {\n\
            int x;\n\
            void f() {\n\
                doesNotExist.|\n\
                this.x = 1;\n\
            }\n\
        }";
    let found_unknown = at_cursor(Java, unknown_var);
    assert!(
        found_unknown.items.is_empty(),
        "unknown receiver in unlowered chain must offer nothing (REQ-9330): {:?}",
        labels(&found_unknown)
    );
}

#[test]
fn unlowered_chain_resolves_deep_three_hop_field_chain_iteratively() {
    let java = "class C { void cOp() {} }\n\
        class B { C c; }\n\
        class A { B b; }\n\
        class Host {\n\
            int x;\n\
            void f(A a) {\n\
                a.b.c.|\n\
                this.x = 1;\n\
            }\n\
        }";
    assert!(labels(&at_cursor(Java, java)).contains(&"cOp"));
}
