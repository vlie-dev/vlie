// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `types.rs`, `unlowered.rs`, and `unlowered/chain.rs`:
//! nested types in named vs unnamed packages, `Enum`/`Interface`/
//! `AnnotationDecl`/`FunInterface` kinds, skipping anonymous/local classpath
//! classes (`Outer$1`), nested classpath annotation `@` completion, Java
//! qualified `Outer.this.`, `Interface.super.`, `Outer.super.`, enum constant
//! body `this.`, Kotlin `super<Interface>.`, `super@Outer.`, extension
//! receiver `this.`, `this.field.`, `super.field.`, `Type.STATIC_FIELD.`,
//! `Type.NestedType.`, `package.SubPkg.`, `package.Type.`, Java `arr.length.`
//! vs `arr.`, local/anon class field lookup, and backtick-quoted Kotlin
//! identifiers in unlowered chains.

use std::sync::atomic::{AtomicU64, Ordering};

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
use vlie_ide_completion::completion::{CompletionItem, CompletionKind, Completions, completion};
use vlie_ide_tests::library_jar::{class_file, jar_of};
use vlie_salsa::{ClasspathInput, TestDb};

static JAR_SEQ: AtomicU64 = AtomicU64::new(0);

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

fn unique_jar_path(tag: &str) -> std::path::PathBuf {
    let id = JAR_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "vlie-completion-types-{tag}-{}-{id}.jar",
        std::process::id()
    ))
}

fn annotation_class_bytes(binary: &str) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut e = vec![1];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    };
    let pool = [
        utf8(binary),
        vec![7, 0, 1],
        utf8("java/lang/Object"),
        vec![7, 0, 3],
        utf8("java/lang/annotation/Annotation"),
        vec![7, 0, 5],
    ];
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 61];
    out.extend((pool.len() as u16 + 1).to_be_bytes());
    for entry in &pool {
        out.extend(entry);
    }
    // ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT | ACC_ANNOTATION = 0x2601
    out.extend(0x2601u16.to_be_bytes());
    // this_class = #2, super_class = #4, interfaces_count = 1, interface = #6
    out.extend([0, 2, 0, 4, 0, 1, 0, 6]);
    // fields_count = 0, methods_count = 0, attributes_count = 0
    out.extend([0, 0, 0, 0, 0, 0]);
    out
}

#[test]
fn member_types_cover_named_vs_unnamed_packages_and_all_declaration_kinds() {
    let named = "package p;\n\
        public class Outer {\n\
            public static class NestedClass {}\n\
            public interface NestedIface {}\n\
            public enum NestedEnum { A }\n\
            public @interface NestedAnn {}\n\
        }";
    let found_named = at_cursor(
        Java,
        &[(Java, named)],
        "package p;\nclass User { Outer.| x; }",
    );
    assert_eq!(
        item_named(&found_named, "NestedClass").kind,
        CompletionKind::Class
    );
    assert_eq!(
        item_named(&found_named, "NestedClass").detail.as_deref(),
        Some("p.Outer.NestedClass")
    );
    assert_eq!(
        item_named(&found_named, "NestedIface").kind,
        CompletionKind::Interface
    );
    assert_eq!(
        item_named(&found_named, "NestedEnum").kind,
        CompletionKind::Enum
    );
    assert_eq!(
        item_named(&found_named, "NestedAnn").kind,
        CompletionKind::Interface
    );

    let unnamed = "public class RootOuter {\n\
        public static class RootInner {}\n\
    }";
    let found_unnamed = at_cursor(Java, &[(Java, unnamed)], "class User { RootOuter.| x; }");
    let inner = item_named(&found_unnamed, "RootInner");
    assert_eq!(inner.detail.as_deref(), Some("RootOuter.RootInner"));

    // Kotlin `fun interface` maps to CompletionKind::Interface.
    let kt_fun_iface = "class Container {\n\
        fun interface Callback { fun invoke() }\n\
    }\n\
    fun f(c: Container.|) {}";
    let found_kt = at_cursor(Kotlin, &[], kt_fun_iface);
    assert_eq!(
        item_named(&found_kt, "Callback").kind,
        CompletionKind::Interface
    );
}

#[test]
fn classpath_member_types_skip_anonymous_and_local_dollar_classes() {
    let jar_path = unique_jar_path("anon-skip");
    let outer = class_file("lib/Outer", 61);
    let inner = class_file("lib/Outer$Inner", 61);
    let anon = class_file("lib/Outer$1", 61);
    let local = class_file("lib/Outer$1Local", 61);
    let entry = jar_of(
        jar_path.clone(),
        &[
            ("lib/Outer.class", &outer),
            ("lib/Outer$Inner.class", &inner),
            ("lib/Outer$1.class", &anon),
            ("lib/Outer$1Local.class", &local),
        ],
    );
    let text = "package app;\nimport lib.Outer;\nclass User { Outer.| x; }";
    let offset = TextSize::of(&text[..text.find('|').unwrap()]);
    let cleaned = text.replacen('|', "", 1);
    let mut db = TestDb::new();
    let file = db.add_java(&cleaned).0;
    let classpath = ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();

    let found = completion(db.db(), file, offset);
    let names = labels(&found);
    assert!(names.contains(&"Inner"), "{names:?}");
    assert!(
        !names.contains(&"1"),
        "anonymous class Outer$1 must be skipped: {names:?}"
    );
    assert!(
        !names.contains(&"1Local"),
        "local class Outer$1Local must be skipped: {names:?}"
    );
    drop(db);
    let _ = std::fs::remove_file(&jar_path);
}

#[test]
fn nested_classpath_annotation_completes_after_at_in_java_and_kotlin() {
    let jar_path = unique_jar_path("nested-ann");
    let outer = class_file("lib/Outer", 61);
    let nested_ann = annotation_class_bytes("lib/Outer$NestedMark");
    let nested_plain = class_file("lib/Outer$NestedPlain", 61);
    let entry = jar_of(
        jar_path.clone(),
        &[
            ("lib/Outer.class", &outer),
            ("lib/Outer$NestedMark.class", &nested_ann),
            ("lib/Outer$NestedPlain.class", &nested_plain),
        ],
    );

    for (language, text) in [
        (Java, "package app;\n@Nested|\nclass User {}"),
        (Kotlin, "package app\n@Nested|\nclass User"),
    ] {
        let offset = TextSize::of(&text[..text.find('|').unwrap()]);
        let cleaned = text.replacen('|', "", 1);
        let mut db = TestDb::new();
        let file = db.add_file_lang(&cleaned, language).0;
        let classpath = ClasspathInput::new(db.db(), vec![entry.clone()].into());
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();

        let found = completion(db.db(), file, offset);
        let names = labels(&found);
        assert!(
            names.contains(&"NestedMark"),
            "{language:?}: nested classpath annotation must complete after `@`: {names:?}"
        );
        assert!(
            !names.contains(&"NestedPlain"),
            "{language:?}: nested non-annotation class must not appear after `@`: {names:?}"
        );
        assert_eq!(
            item_named(&found, "NestedMark").import.as_deref(),
            Some("lib.Outer.NestedMark")
        );
    }
    let _ = std::fs::remove_file(&jar_path);
}

#[test]
fn unlowered_java_qualified_outer_this_interface_super_outer_super_and_enum_body() {
    // Qualified `Outer.this.` before `this.x` forces parser-merged unlowered receiver.
    let outer_this = "class Outer {\n\
        int outerField;\n\
        void outerMethod() {}\n\
        class Inner {\n\
            int innerField;\n\
            void f() {\n\
                Outer.this.|\n\
                this.innerField = 1;\n\
            }\n\
        }\n\
    }";
    let found_ot = at_cursor(Java, &[], outer_this);
    let ot_names = labels(&found_ot);
    assert!(ot_names.contains(&"outerField"), "{ot_names:?}");
    assert!(ot_names.contains(&"outerMethod"), "{ot_names:?}");
    assert!(!ot_names.contains(&"innerField"), "{ot_names:?}");

    // `Interface.super.` before `super.toString()` resolves interface default method.
    let iface_super = "interface Greet {\n\
        default void sayHi() {}\n\
    }\n\
    class Impl implements Greet {\n\
        void f() {\n\
            Greet.super.|\n\
            super.toString();\n\
        }\n\
    }";
    let found_is = at_cursor(Java, &[], iface_super);
    assert!(
        labels(&found_is).contains(&"sayHi"),
        "Interface.super. must resolve interface method: {:?}",
        labels(&found_is)
    );

    // `Outer.super.` before `super.toString()` resolves Outer's superclass.
    let outer_super = "class GrandBase {\n\
        void grandMethod() {}\n\
    }\n\
    class Outer extends GrandBase {\n\
        class Inner {\n\
            void f() {\n\
                Outer.super.|\n\
                super.toString();\n\
            }\n\
        }\n\
    }";
    let found_os = at_cursor(Java, &[], outer_super);
    assert!(
        labels(&found_os).contains(&"grandMethod"),
        "Outer.super. must resolve Outer's superclass: {:?}",
        labels(&found_os)
    );

    // Enum constant body `this.` resolves enum constant anonymous body members.
    let enum_body = "enum Mode {\n\
        FAST {\n\
            int boost;\n\
            void run() {\n\
                this.|\n\
                this.boost = 1;\n\
            }\n\
        };\n\
        int shared;\n\
    }";
    let found_eb = at_cursor(Java, &[], enum_body);
    let eb_names = labels(&found_eb);
    assert!(eb_names.contains(&"boost"), "{eb_names:?}");
    assert!(eb_names.contains(&"shared"), "{eb_names:?}");
}

#[test]
fn unlowered_kotlin_super_interface_super_labeled_and_extension_this() {
    // `super<Interface>.`
    let super_iface = "interface Alpha { fun alphaOp() {} }\n\
        interface Beta { fun betaOp() {} }\n\
        class Both : Alpha, Beta {\n\
            fun f() {\n\
                super<Alpha>.|\n\
                super<Beta>.betaOp()\n\
            }\n\
        }";
    let found_si = at_cursor(Kotlin, &[], super_iface);
    let si_names = labels(&found_si);
    assert!(si_names.contains(&"alphaOp"), "{si_names:?}");
    assert!(!si_names.contains(&"betaOp"), "{si_names:?}");

    // `super@Outer.`
    let super_outer = "open class OuterBase { fun outerBaseOp() {} }\n\
        class Outer : OuterBase() {\n\
            inner class Inner {\n\
                fun f() {\n\
                    super@Outer.|\n\
                    this.toString()\n\
                }\n\
            }\n\
        }";
    let found_so = at_cursor(Kotlin, &[], super_outer);
    assert!(
        labels(&found_so).contains(&"outerBaseOp"),
        "super@Outer. must resolve Outer's superclass: {:?}",
        labels(&found_so)
    );

    // Extension receiver `this.` when unlowered inside an extension function.
    let ext_this = "class Box { fun openBox() {} }\n\
        fun Box.work() {\n\
            this.|\n\
            super.toString()\n\
        }";
    let found_ext = at_cursor(Kotlin, &[], ext_this);
    assert!(
        labels(&found_ext).contains(&"openBox"),
        "extension function `this.` must resolve receiver Box: {:?}",
        labels(&found_ext)
    );
}

#[test]
fn unlowered_chain_handles_this_field_super_field_static_field_nested_type_and_packages() {
    let setup = "package demo.sub;\n\
        public class Leaf { public void leafOp() {} }\n\
        public class StaticHost {\n\
            public static Leaf SHARED;\n\
            public static class Nested { public static void nestedOp() {} }\n\
        }";

    // `this.field.` and `super.field.` before `this.x = 1`.
    let this_super_field = "package app;\n\
        import demo.sub.Leaf;\n\
        class Base { Leaf superLeaf; }\n\
        class Child extends Base {\n\
            Leaf ownLeaf;\n\
            int x;\n\
            void f() {\n\
                this.ownLeaf.|\n\
                this.x = 1;\n\
            }\n\
        }";
    assert!(labels(&at_cursor(Java, &[(Java, setup)], this_super_field)).contains(&"leafOp"));

    let super_field = this_super_field.replace("this.ownLeaf.|", "super.superLeaf.|");
    assert!(labels(&at_cursor(Java, &[(Java, setup)], &super_field)).contains(&"leafOp"));

    // `Type.STATIC_FIELD.` and `Type.NestedType.`
    let static_field = "package app;\n\
        import demo.sub.StaticHost;\n\
        class User {\n\
            int x;\n\
            void f() {\n\
                StaticHost.SHARED.|\n\
                this.x = 1;\n\
            }\n\
        }";
    assert!(labels(&at_cursor(Java, &[(Java, setup)], static_field)).contains(&"leafOp"));

    let nested_type = static_field.replace("StaticHost.SHARED.|", "StaticHost.Nested.|");
    assert!(labels(&at_cursor(Java, &[(Java, setup)], &nested_type)).contains(&"nestedOp"));

    // `package.SubPkg.` and `package.Type.`
    let pkg_sub = static_field.replace("StaticHost.SHARED.|", "demo.sub.|");
    let pkg_sub_res = at_cursor(Java, &[(Java, setup)], &pkg_sub);
    let pkg_sub_names = labels(&pkg_sub_res);
    assert!(pkg_sub_names.contains(&"Leaf"), "{pkg_sub_names:?}");
    assert!(pkg_sub_names.contains(&"StaticHost"), "{pkg_sub_names:?}");

    let pkg_type = static_field.replace("StaticHost.SHARED.|", "demo.sub.StaticHost.|");
    let pkg_type_res = at_cursor(Java, &[(Java, setup)], &pkg_type);
    let pkg_type_names = labels(&pkg_type_res);
    assert!(pkg_type_names.contains(&"SHARED"), "{pkg_type_names:?}");
    assert!(pkg_type_names.contains(&"Nested"), "{pkg_type_names:?}");
}

#[test]
fn unlowered_chain_java_array_offers_array_members_while_array_length_dot_offers_none() {
    let arr_dot = "class A {\n\
        int x;\n\
        void f(int[] arr) {\n\
            arr.|\n\
            this.x = 1;\n\
        }\n\
    }";
    let found_arr = at_cursor(Java, &[], arr_dot);
    let names = labels(&found_arr);
    assert!(names.contains(&"length"), "{names:?}");
    assert!(names.contains(&"clone"), "{names:?}");

    let arr_len_dot = arr_dot.replace("arr.|", "arr.length.|");
    let found_len = at_cursor(Java, &[], &arr_len_dot);
    assert!(
        found_len.items.is_empty(),
        "arr.length. (primitive int) must offer nothing: {:?}",
        labels(&found_len)
    );
}

#[test]
fn unlowered_chain_resolves_local_and_anonymous_class_fields() {
    let local_chain = "class Leaf { void leafPing() {} }\n\
        class Host {\n\
            int x;\n\
            void f() {\n\
                class LocalHolder { Leaf innerLeaf; }\n\
                LocalHolder holder = new LocalHolder();\n\
                holder.innerLeaf.|\n\
                this.x = 1;\n\
            }\n\
        }";
    assert!(
        labels(&at_cursor(Java, &[], local_chain)).contains(&"leafPing"),
        "local class field in unlowered chain must resolve"
    );

    let anon_chain = "class Leaf { void leafPing() {} }\n\
        interface Base { void go(); }\n\
        class Host {\n\
            void f() {\n\
                Base b = new Base() {\n\
                    Leaf anonLeaf;\n\
                    int x;\n\
                    public void go() {\n\
                        this.anonLeaf.|\n\
                        this.x = 1;\n\
                    }\n\
                };\n\
            }\n\
        }";
    assert!(
        labels(&at_cursor(Java, &[], anon_chain)).contains(&"leafPing"),
        "anonymous class field in unlowered chain must resolve"
    );
}

#[test]
fn unlowered_chain_handles_backtick_quoted_kotlin_identifiers() {
    let text = "class Leaf { fun leafOp() {} }\n\
        class Holder { val `my leaf`: Leaf = Leaf() }\n\
        fun f(holder: Holder) {\n\
            val `my holder` = holder\n\
            `my holder`.`my leaf`.|\n\
            super.toString()\n\
        }";
    let found = at_cursor(Kotlin, &[], text);
    assert!(
        labels(&found).contains(&"leafOp"),
        "backtick-quoted Kotlin identifiers in unlowered chain must resolve: {:?}",
        labels(&found)
    );
}
