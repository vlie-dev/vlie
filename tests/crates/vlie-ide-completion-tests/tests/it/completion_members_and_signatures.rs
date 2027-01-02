// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `members.rs` and `members/signature.rs`: local/anonymous
//! class static vs instance members, `@Deprecated` on local/anon members,
//! Java `Object` vs Kotlin `Any` penalties, Kotlin `object` / `companion
//! object` access via type name, generic method-level type parameters at the
//! same index, nested generic erasure, and Kotlin nullability stripping.

use rowan::TextSize;
use vlie_core::Language::{self, Java, Kotlin};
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
fn java_local_class_separates_static_and_instance_members() {
    let instance_text = "class Host {\n\
        void run() {\n\
            class Local {\n\
                int instField;\n\
                void instMethod() {}\n\
                static int STAT_FIELD = 1;\n\
                static void statMethod() {}\n\
            }\n\
            Local loc = new Local();\n\
            loc.|\n\
        }\n\
    }";
    let inst = at_cursor(Java, &[], instance_text);
    let inst_names = labels(&inst);
    assert!(inst_names.contains(&"instField"), "{inst_names:?}");
    assert!(inst_names.contains(&"instMethod"), "{inst_names:?}");
    assert!(
        !inst_names.contains(&"STAT_FIELD"),
        "instance receiver must not show static field: {inst_names:?}"
    );
    assert!(
        !inst_names.contains(&"statMethod"),
        "instance receiver must not show static method: {inst_names:?}"
    );

    let static_text = "class Host {\n\
        void run() {\n\
            class Local {\n\
                int instField;\n\
                void instMethod() {}\n\
                static int STAT_FIELD = 1;\n\
                static void statMethod() {}\n\
            }\n\
            Local.|\n\
        }\n\
    }";
    let stat = at_cursor(Java, &[], static_text);
    let stat_names = labels(&stat);
    assert!(stat_names.contains(&"STAT_FIELD"), "{stat_names:?}");
    assert!(stat_names.contains(&"statMethod"), "{stat_names:?}");
    assert!(
        !stat_names.contains(&"instField"),
        "type receiver must not show instance field: {stat_names:?}"
    );
    assert!(
        !stat_names.contains(&"instMethod"),
        "type receiver must not show instance method: {stat_names:?}"
    );
}

#[test]
fn java_local_and_anonymous_class_deprecated_members_carry_flag_and_penalty() {
    let local_text = "class Host {\n\
        void run() {\n\
            class Local {\n\
                @Deprecated\n\
                void oldLocal() {}\n\
                void freshLocal() {}\n\
                @Deprecated\n\
                int oldField;\n\
            }\n\
            Local loc = new Local();\n\
            loc.|\n\
        }\n\
    }";
    let found_local = at_cursor(Java, &[], local_text);
    let old_m = item_named(&found_local, "oldLocal");
    let fresh_m = item_named(&found_local, "freshLocal");
    let old_f = item_named(&found_local, "oldField");
    assert!(old_m.deprecated);
    assert!(!fresh_m.deprecated);
    assert!(old_f.deprecated);
    assert_eq!(fresh_m.score - old_m.score, 50);

    let anon_text = "interface Task { void go(); }\n\
        class Host {\n\
            void run() {\n\
                Task t = new Task() {\n\
                    @Deprecated\n\
                    void legacyStep() {}\n\
                    void currentStep() {}\n\
                    public void go() { this.| }\n\
                };\n\
            }\n\
        }";
    let found_anon = at_cursor(Java, &[], anon_text);
    let legacy = item_named(&found_anon, "legacyStep");
    let current = item_named(&found_anon, "currentStep");
    assert!(legacy.deprecated);
    assert!(!current.deprecated);
    assert_eq!(current.score - legacy.score, 50);
}

#[test]
fn java_object_and_kotlin_any_members_receive_object_penalty() {
    let java_obj = "package java.lang;\n\
        public class Object {\n\
            public String toString() { return null; }\n\
            public int hashCode() { return 0; }\n\
        }";
    let java_src = "class Base { void inherited() {} }\n\
        class Child extends Base {\n\
            void own() {}\n\
            void f() { this.| }\n\
        }";
    let found_java = at_cursor(Java, &[(Java, java_obj)], java_src);
    let own = item_named(&found_java, "own");
    let inherited = item_named(&found_java, "inherited");
    let to_string = item_named(&found_java, "toString");
    assert_eq!(own.score, 40);
    assert_eq!(inherited.score, 35);
    assert_eq!(
        to_string.score, 5,
        "Object member gets inherited 35 - 30 Object penalty = 5"
    );

    let kt_any = "package kotlin\n\
        open class Any {\n\
            open fun toString(): String = \"\"\n\
            open fun hashCode(): Int = 0\n\
        }";
    let kt_src = "open class Base { fun inherited() {} }\n\
        class Child : Base() {\n\
            fun own() {}\n\
            fun f() { this.| }\n\
        }";
    let found_kt = at_cursor(Kotlin, &[(Kotlin, kt_any)], kt_src);
    let kt_own = item_named(&found_kt, "own");
    let kt_inherited = item_named(&found_kt, "inherited");
    let kt_to_string = item_named(&found_kt, "toString");
    assert_eq!(kt_own.score, 40);
    assert_eq!(kt_inherited.score, 35);
    assert_eq!(
        kt_to_string.score, 5,
        "Kotlin Any member gets inherited 35 - 30 Any penalty = 5"
    );
}

#[test]
fn kotlin_object_and_companion_object_members_and_extensions_via_type_name() {
    let text = "object Registry {\n\
            val version: Int = 1\n\
            fun lookup(key: String): Int = 0\n\
        }\n\
        fun Registry.extraLookup() {}\n\
        class Service {\n\
            companion object {\n\
                val defaultPort: Int = 8080\n\
                fun create(): Service = Service()\n\
            }\n\
            fun instanceOnly() {}\n\
        }\n\
        fun Service.Companion.companionExt() {}\n\
        fun useRegistry() { Registry.| }";
    let reg = at_cursor(Kotlin, &[], text);
    let reg_names = labels(&reg);
    assert!(reg_names.contains(&"version"), "{reg_names:?}");
    assert!(reg_names.contains(&"lookup"), "{reg_names:?}");
    assert!(reg_names.contains(&"extraLookup"), "{reg_names:?}");

    let svc_text = text.replace("Registry.|", "Service.|");
    let svc = at_cursor(Kotlin, &[], &svc_text);
    let svc_names = labels(&svc);
    assert!(svc_names.contains(&"defaultPort"), "{svc_names:?}");
    assert!(svc_names.contains(&"create"), "{svc_names:?}");
    assert!(svc_names.contains(&"companionExt"), "{svc_names:?}");
    assert!(
        !svc_names.contains(&"instanceOnly"),
        "companion access via Service. must not show instance methods: {svc_names:?}"
    );
}

#[test]
fn generic_method_type_parameters_at_same_index_deduplicate_override() {
    let java = "class Base {\n\
            <T> T identity(T value) { return value; }\n\
            <A, B> void pair(A first, B second) {}\n\
        }\n\
        class Sub extends Base {\n\
            @Override\n\
            <U> U identity(U value) { return value; }\n\
            @Override\n\
            <X, Y> void pair(X first, Y second) {}\n\
            void f() { this.| }\n\
        }";
    let found = at_cursor(Java, &[], java);
    assert_eq!(
        labels(&found).iter().filter(|&&l| l == "identity").count(),
        1,
        "<U> identity(U) overrides <T> identity(T) and must not duplicate: {:?}",
        labels(&found)
    );
    assert_eq!(
        labels(&found).iter().filter(|&&l| l == "pair").count(),
        1,
        "<X, Y> pair(X, Y) overrides <A, B> pair(A, B) and must not duplicate: {:?}",
        labels(&found)
    );
}

#[test]
fn generic_method_type_parameters_in_kotlin_deduplicate_override() {
    let kotlin = "open class Base {\n\
            open fun <T> wrap(item: T): T = item\n\
        }\n\
        class Sub : Base() {\n\
            override fun <U> wrap(item: U): U = item\n\
            fun f() { this.| }\n\
        }";
    let found = at_cursor(Kotlin, &[], kotlin);
    assert_eq!(
        labels(&found).iter().filter(|&&l| l == "wrap").count(),
        1,
        "Kotlin generic method override must deduplicate: {:?}",
        labels(&found)
    );
}

#[test]
fn incomplete_classpath_preserves_distinct_method_type_param_and_concrete_overloads() {
    // `Missing` is unresolved, so `Signature::resolved` is `None` and the
    // written-signature fallback decides. `<T> void pick(T, Missing)` must NOT
    // collapse with `void pick(String, Missing)`, while `<U> void pick(U, Missing)`
    // overriding `<T> void pick(T, Missing)` still deduplicates.
    let java = "class Base {\n\
            <T> void pick(T x, Missing y) {}\n\
            void pick(String x, Missing y) {}\n\
        }\n\
        class Sub extends Base {\n\
            @Override\n\
            <U> void pick(U x, Missing y) {}\n\
            void f() { this.| }\n\
        }";
    let found = at_cursor(Java, &[], java);
    let picks: Vec<_> = found.items.iter().filter(|i| i.label == "pick").collect();
    assert_eq!(
        picks.len(),
        2,
        "distinct <T> pick(T, Missing) and pick(String, Missing) must both stay: {:?}",
        picks
            .iter()
            .map(|i| (&i.label, &i.detail))
            .collect::<Vec<_>>()
    );
}

#[test]
fn generic_method_type_parameter_at_different_index_is_not_falsely_deduplicated() {
    let java = "class Host {\n\
            <A, B> void pick(A x) {}\n\
            <A, B> void pick(B x) {}\n\
            void f() { this.| }\n\
        }";
    let found = at_cursor(Java, &[], java);
    let picks: Vec<_> = found.items.iter().filter(|i| i.label == "pick").collect();
    assert_eq!(
        picks.len(),
        2,
        "type parameters at different indices (0 vs 1) must stay distinct: {picks:?}"
    );
}

#[test]
fn nested_generic_erasure_deduplicates_unresolved_overrides_and_keeps_distinct_overloads() {
    // MissingMap and MissingList are intentionally unresolved so Signature falls
    // back to WrittenParam erasure (`MissingMap<K, MissingList<V>>[]` -> `MissingMap[]`).
    let java = "class Base {\n\
            void handle(MissingMap<String, MissingList<Integer>>[] table) {}\n\
            void handle(MissingList<String>[] items) {}\n\
        }\n\
        class Sub extends Base {\n\
            @Override\n\
            void handle(MissingMap<Object, MissingList<Double>>[] table) {}\n\
            void f() { this.| }\n\
        }";
    let found = at_cursor(Java, &[], java);
    let handles: Vec<_> = found.items.iter().filter(|i| i.label == "handle").collect();
    assert_eq!(
        handles.len(),
        2,
        "nested generic array erasure must merge MissingMap<...>[] override while keeping MissingList[] overload: {handles:?}"
    );
}

#[test]
fn kotlin_nullability_stripping_deduplicates_override_of_java_method() {
    let java = "package p;\n\
        public class JavaBase {\n\
            public void process(String text) {}\n\
        }";
    let kotlin = "package p\n\
        class KotlinSub : JavaBase() {\n\
            override fun process(text: String?) {}\n\
            fun f() { this.| }\n\
        }";
    let found = at_cursor(Kotlin, &[(Java, java)], kotlin);
    assert_eq!(
        labels(&found).iter().filter(|&&l| l == "process").count(),
        1,
        "Kotlin nullable String? overriding Java platform String must deduplicate: {:?}",
        labels(&found)
    );
}

#[test]
fn overloads_with_different_arity_or_types_all_remain_in_member_list() {
    let java = "class Store {\n\
            void put(int a) {}\n\
            void put(long a) {}\n\
            void put(int a, int b) {}\n\
            void f() { this.| }\n\
        }";
    let found = at_cursor(Java, &[], java);
    let puts: Vec<_> = found.items.iter().filter(|i| i.label == "put").collect();
    assert_eq!(puts.len(), 3, "{puts:?}");
    assert!(puts.iter().all(|p| p.kind == CompletionKind::Method));
}

#[test]
fn visibility_filters_private_and_package_private_members_across_packages() {
    let decl = "package p;\n\
        public class Box {\n\
            public int pubField;\n\
            protected int protField;\n\
            int pkgField;\n\
            private int privField;\n\
        }";
    let same_pkg = at_cursor(
        Java,
        &[(Java, decl)],
        "package p;\nclass User { void f(Box b) { b.| } }",
    );
    let same_names = labels(&same_pkg);
    assert!(same_names.contains(&"pubField"));
    assert!(same_names.contains(&"protField"));
    assert!(same_names.contains(&"pkgField"));
    assert!(!same_names.contains(&"privField"));

    let other_pkg = at_cursor(
        Java,
        &[(Java, decl)],
        "package q;\nimport p.Box;\nclass User { void f(Box b) { b.| } }",
    );
    let other_names = labels(&other_pkg);
    assert!(other_names.contains(&"pubField"));
    assert!(!other_names.contains(&"protField"));
    assert!(!other_names.contains(&"pkgField"));
    assert!(!other_names.contains(&"privField"));
}
