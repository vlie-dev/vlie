// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::TargetVersions;
    use vlie_salsa::{LanguageVersions, TestDb};

    use vlie_analysis_hir_java::java::jdk_methods::*;
use vlie_core::{JavaVersion, KotlinVersion, Language};
use vlie_salsa::SourceFile;
use vlie_hir_queries::DefKind;

    const fn entry(
        owner: &'static str,
        name: &'static str,
        params: &'static [&'static str],
    ) -> JdkMethod {
        JdkMethod {
            owner,
            name,
            params,
            since: Availability::ALWAYS,
            receiver: Receiver::Exact,
        }
    }

    const STRING_IS_EMPTY: JdkMethod = entry("java.lang.String", "isEmpty", &[]);
    const COLLECTION_IS_EMPTY: JdkMethod = JdkMethod {
        receiver: Receiver::AnySubtype,
        ..entry("java.util.Collection", "isEmpty", &[])
    };
    const COLLECTION_ADD: JdkMethod = JdkMethod {
        receiver: Receiver::AnySubtype,
        ..entry("java.util.Collection", "add", &["java.lang.Object"])
    };
    const STRING_IS_BLANK: JdkMethod = JdkMethod {
        since: Availability::java(11),
        ..entry("java.lang.String", "isBlank", &[])
    };
    const STRING_INDEX_OF: JdkMethod = entry("java.lang.String", "indexOf", &["int", "int"]);
    const STRING_FROM_CHARS: JdkMethod = entry("java.lang.String", "copyValueOf", &["char[]"]);

    const JAVA: &str = "\
// ===== file: java/lang/Object.java =====
package java.lang;
public class Object {}
// ===== file: java/lang/String.java =====
package java.lang;
public final class String {
    public boolean isEmpty() { return true; }
    public boolean isBlank() { return true; }
    public int indexOf(int ch, int from) { return 0; }
    public static String copyValueOf(char[] data) { return null; }
}
// ===== file: java/util/Collection.java =====
package java.util;
public interface Collection<E> { boolean isEmpty(); boolean add(E e); }
// ===== file: java/util/ArrayList.java =====
package java.util;
public class ArrayList<E> implements Collection<E> {
    public boolean isEmpty() { return true; }
    public boolean add(E e) { return true; }
}
// ===== file: p/String.java =====
package p;
public final class String { public boolean isEmpty() { return true; } }
// ===== file: p/MyList.java =====
package p;
public class MyList extends java.util.ArrayList<java.lang.String> {
    public boolean isEmpty() { return false; }
}
// ===== file: p/Names.java =====
package p;
public class Names implements java.util.Collection<java.lang.String> {
    public boolean isEmpty() { return true; }
    public boolean add(java.lang.String s) { return true; }
}
// ===== file: p/Use.java =====
package p;
class Use {
    void run(java.lang.String s, p.String own, MyList mine, Names names,
             java.util.ArrayList<java.lang.String> list, char[] chars) {
        s.isEmpty();
        s.isBlank();
        s.indexOf(1, 2);
        java.lang.String.copyValueOf(chars);
        own.isEmpty();
        mine.isEmpty();
        list.isEmpty();
        names.add(\"x\");
        new java.util.Collection<java.lang.String>() {
            public boolean isEmpty() { return true; }
            public boolean add(java.lang.String s) { return true; }
        }.isEmpty();
    }
}
";

    /// The language versions of `java` and a Kotlin language version.
    fn set_versions(db: &mut TestDb, java: u8) {
        let versions = TargetVersions {
            java: JavaVersion(java),
            ..TargetVersions::default()
        };
        let lv = LanguageVersions::new(db.db(), std::collections::BTreeMap::new(), versions);
        db.db_mut().set_language_versions(lv);
    }

    fn load(source: &str, language: Language, java: u8) -> (TestDb, SourceFile) {
        let mut db = TestDb::new();
        let files = db.load_fixture(source, language);
        set_versions(&mut db, java);
        db.seal_workspace();
        let last = files.last().copied().expect("a fixture file");
        (db, last)
    }

    /// Whether `table` matches the call of `receiver.name` in `file`, found
    /// by the binary name of the method's declaring class and its name.
    fn matched(
        db: &TestDb,
        file: SourceFile,
        table: &[JdkMethod],
        owner: &str,
        name: &str,
    ) -> bool {
        let db = db.db();
        let mut found = Vec::new();
        let mut seen = Vec::new();
        for func in vlie_hir_queries::file_functions(db, file) {
            let inference = vlie_inference_bodies::inference(db, func);
            for def in inference.call_resolutions.values() {
                let DefKind::Function(member) = def.kind else {
                    continue;
                };
                let lookup = Lookup::of_file(db, file);
                seen.push((lookup.method_name(member), lookup.binary_name(member.owner)));
                if lookup.method_name(member).as_deref() == Some(name)
                    && lookup.binary_name(member.owner) == owner
                {
                    found.push(find_resolved(db, file, table, def).is_some());
                }
            }
        }
        assert!(
            !found.is_empty(),
            "no resolved call of {owner}.{name}: {:?}",
            seen
        );
        found.iter().all(|m| *m)
    }

    #[test]
    fn resolved_string_is_empty_matches_and_a_user_string_does_not() {
        let (db, file) = load(JAVA, Language::Java, 17);
        assert!(matched(
            &db,
            file,
            &[STRING_IS_EMPTY],
            "java.lang.String",
            "isEmpty"
        ));
        assert!(!matched(
            &db,
            file,
            &[STRING_IS_EMPTY],
            "p.String",
            "isEmpty"
        ));
    }

    #[test]
    fn primitive_and_array_parameters_match_their_java_spelling() {
        let (db, file) = load(JAVA, Language::Java, 17);
        assert!(matched(
            &db,
            file,
            &[STRING_INDEX_OF],
            "java.lang.String",
            "indexOf"
        ));
        assert!(matched(
            &db,
            file,
            &[STRING_FROM_CHARS],
            "java.lang.String",
            "copyValueOf"
        ));
        let wrong = entry("java.lang.String", "indexOf", &["Int", "Int"]);
        assert!(!matched(&db, file, &[wrong], "java.lang.String", "indexOf"));
    }

    #[test]
    fn an_override_matches_only_when_subtypes_are_allowed() {
        let (db, file) = load(JAVA, Language::Java, 17);
        let exact = JdkMethod {
            receiver: Receiver::Exact,
            ..COLLECTION_IS_EMPTY
        };
        assert!(matched(
            &db,
            file,
            &[COLLECTION_IS_EMPTY],
            "p.MyList",
            "isEmpty"
        ));
        assert!(!matched(&db, file, &[exact], "p.MyList", "isEmpty"));
        assert!(matched(
            &db,
            file,
            &[COLLECTION_IS_EMPTY],
            "java.util.ArrayList",
            "isEmpty"
        ));
    }

    #[test]
    fn an_override_with_a_generic_parameter_matches_the_erased_entry() {
        let (db, file) = load(JAVA, Language::Java, 17);
        assert!(matched(&db, file, &[COLLECTION_ADD], "p.Names", "add"));
        let exact = JdkMethod {
            receiver: Receiver::Exact,
            ..COLLECTION_ADD
        };
        assert!(!matched(&db, file, &[exact], "p.Names", "add"));
        let other = JdkMethod {
            params: &["java.lang.String"],
            ..COLLECTION_ADD
        };
        assert!(!matched(&db, file, &[other], "p.Names", "add"));
    }

    #[test]
    fn an_anonymous_class_override_matches_when_subtypes_are_allowed() {
        // An anonymous class has no binary name of its own: its owner is `""`.
        let (db, file) = load(JAVA, Language::Java, 17);
        assert!(matched(&db, file, &[COLLECTION_IS_EMPTY], "", "isEmpty"));
        let exact = JdkMethod {
            receiver: Receiver::Exact,
            ..COLLECTION_IS_EMPTY
        };
        assert!(!matched(&db, file, &[exact], "", "isEmpty"));
    }

    #[test]
    fn an_entry_with_a_release_matches_only_from_that_release() {
        let (below, file) = load(JAVA, Language::Java, 10);
        assert!(!matched(
            &below,
            file,
            &[STRING_IS_BLANK],
            "java.lang.String",
            "isBlank"
        ));
        let (at, file) = load(JAVA, Language::Java, 11);
        assert!(matched(
            &at,
            file,
            &[STRING_IS_BLANK],
            "java.lang.String",
            "isBlank"
        ));
    }

    #[test]
    fn a_kotlin_call_matches_a_plain_jdk_class_and_a_mapped_type() {
        const KOTLIN: &str = "\
// ===== file: java/lang/String.java =====
package java.lang;
public final class String { public boolean isEmpty() { return true; } }
// ===== file: java/util/Collection.java =====
package java.util;
public interface Collection<E> { boolean isEmpty(); }
// ===== file: kotlin/collections/Collections.kt =====
package kotlin.collections
interface Collection<out E> { fun isEmpty(): Boolean }
interface MutableCollection<E> : Collection<E> { fun add(e: E): Boolean }
interface MutableList<E> : MutableCollection<E>
// ===== file: use.kt =====
package p
fun run(s: java.lang.String, l: kotlin.collections.MutableList<kotlin.String>) {
    s.isEmpty()
    l.isEmpty()
    l.add(null)
}
";
        let (db, file) = load(KOTLIN, Language::Kotlin, 17);
        let table = [STRING_IS_EMPTY, COLLECTION_IS_EMPTY];
        assert!(matched(&db, file, &table, "java.lang.String", "isEmpty"));
        assert!(matched(
            &db,
            file,
            &table,
            "java.util.Collection",
            "isEmpty"
        ));
    }

    #[test]
    fn the_kotlin_gate_reads_the_api_version_not_the_language_version() {
        use std::collections::BTreeMap;
        use std::sync::Arc;
        use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

        let gated = Availability {
            java: None,
            kotlin: Some(KotlinVersion::V2_1),
        };
        let mut db = TestDb::new();
        let (sf, id) = db.add_kotlin("fun f() {}\n");
        let versions = LanguageVersions::new(
            db.db(),
            BTreeMap::new(),
            TargetVersions {
                kotlin: KotlinVersion::V2_2,
                ..TargetVersions::default()
            },
        );
        db.db_mut().set_language_versions(versions);
        let comp_id = CompilationId {
            module: "app".into(),
            name: "main".into(),
        };
        let by_file = BTreeMap::from([(id, comp_id.clone())]);
        let comps = BTreeMap::from([(
            comp_id.clone(),
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(&[
                    "-api-version=2.0".to_string()
                ]))),
                ..Compilation::default()
            },
        )]);
        let table = FileCompilations::new(db.db(), by_file.clone(), comps);
        db.db_mut().set_file_compilations(table);
        db.seal_workspace();

        let old_api = TargetRelease::of_file(db.db(), sf);
        assert!(!gated.permits(Language::Kotlin, &old_api));
        assert!(gated.permits(Language::Java, &old_api));

        let unset_table = FileCompilations::new(
            db.db(),
            by_file,
            BTreeMap::from([(comp_id, Compilation::default())]),
        );
        db.db_mut().set_file_compilations(unset_table);
        let unset = TargetRelease::of_file(db.db(), sf);
        assert!(gated.permits(Language::Kotlin, &unset));
    }

    #[test]
    fn declared_below_detects_anonymous_class_override() {
        let (mut db, file) = TestDb::single_java(
            "package p;\n\
             class Base { public int size() { return 0; } }\n\
             class Use { Base make() { return new Base() { public int size() { return 1; } }; } }\n",
        );
        db.seal_workspace();
        let db_ref = db.db();
        let anon_tid = vlie_hir_queries::file_functions(db_ref, file)
            .into_iter()
            .find_map(|func| {
                let infer = vlie_inference_bodies::inference(db_ref, func);
                infer
                    .expr_types
                    .values()
                    .find_map(|ty| match ty.kind(db_ref) {
                        vlie_type_model::TypeKind::Applied { base, .. }
                            if matches!(
                                base.origin(db_ref),
                                vlie_salsa::DeclOrigin::Anonymous { .. }
                            ) =>
                        {
                            Some(*base)
                        }
                        _ => None,
                    })
            })
            .expect("anonymous subclass TypeId");
        assert!(declared_below(db_ref, file, anon_tid, "p.Base", "size"));
    }
