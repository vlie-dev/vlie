// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::TargetVersions;
use vlie_salsa::LanguageVersions;
use vlie_test_mocks::TestDb;

use vlie_analysis_hir_java::java::jdk_methods::*;
use vlie_core::{JavaVersion, KotlinVersion, Language};
use vlie_hir_queries::DefKind;
use vlie_salsa::SourceFile;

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
fn matched(db: &TestDb, file: SourceFile, table: &[JdkMethod], owner: &str, name: &str) -> bool {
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

#[test]
fn availability_uses_the_matching_language_bound_including_scripts() {
    let gate = Availability {
        java: Some(JavaVersion(11)),
        kotlin: Some(KotlinVersion::V2_1),
    };
    for (java, kotlin_api, java_expected, kotlin_expected) in [
        (10, KotlinVersion::V2_0, false, false),
        (11, KotlinVersion::V2_0, true, false),
        (10, KotlinVersion::V2_1, false, true),
        (11, KotlinVersion::V2_1, true, true),
    ] {
        let releases = TargetRelease {
            java: JavaVersion(java),
            kotlin_api,
        };
        assert_eq!(gate.permits(Language::Java, &releases), java_expected);
        assert_eq!(gate.permits(Language::Kotlin, &releases), kotlin_expected);
        assert_eq!(
            gate.permits(Language::KotlinScript, &releases),
            kotlin_expected
        );
        assert!(gate.permits(Language::Groovy, &releases));
        assert!(Availability::ALWAYS.permits(Language::Java, &releases));
        assert!(Availability::ALWAYS.permits(Language::KotlinScript, &releases));
    }
}

#[test]
fn constructor_lookup_uses_parameter_erasures_and_skips_unavailable_candidates() {
    let source = "class Base { Base(int[][] data) {} } class C { Object f(int[][] data) { return new Base(data); } }";
    let (db, file) = crate::checks::fixture(source, &[crate::checks::OBJECT]);
    let db = db.db();
    let constructor = entry("Base", "<init>", &["int[][]"]);
    let table = [
        entry("Base", "<init>", &["int[]"]),
        JdkMethod {
            since: Availability::java(99),
            ..constructor
        },
        constructor,
    ];
    let resolutions = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .flat_map(|func| {
            let inference = vlie_inference_bodies::inference(db, func);
            inference.constructor_resolutions().iter().map(|(_, def)| *def).collect::<Vec<_>>()
        })
        .filter(|def| matches!(def.kind, DefKind::Constructor(member) if Lookup::of_file(db, file).binary_name(member.owner) == "Base"))
        .collect::<Vec<_>>();
    assert_eq!(resolutions.len(), 1);
    let found = find_resolved(db, file, &table, &resolutions[0]).expect("constructor identity");
    assert!(std::ptr::eq(found, &table[2]));
    assert!(find_resolved(db, file, &table[..2], &resolutions[0]).is_none());
}

#[test]
fn binary_jdk_method_matching_uses_classfile_signature_and_nested_binary_name() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, InnerClassSpec, class_file_bytes, install_class_archive,
    };

    let source =
        "class C { Object f(java.util.Map.Entry e, int[][] values) { return e.get(values); } }";
    let (mut db, file) = crate::checks::fixture(source, &[crate::checks::OBJECT]);
    let inner = || InnerClassSpec {
        internal_name: "java/util/Map$Entry",
        outer_internal: Some("java/util/Map"),
        inner_simple: Some("Entry"),
        access_flags: 0x0609,
    };
    let map = class_file_bytes(&ClassFileSpec {
        internal_name: "java/util/Map",
        access_flags: 0x0601,
        inner_classes: &[inner()],
        ..Default::default()
    });
    let nested = |descriptor| {
        class_file_bytes(&ClassFileSpec {
            internal_name: "java/util/Map$Entry",
            access_flags: 0x0601,
            inner_classes: &[inner()],
            methods: &[ClassMemberSpec {
                name: "get",
                descriptor,
                access_flags: 0x0401,
                ..Default::default()
            }],
            ..Default::default()
        })
    };
    let bytes = nested("([[I)Ljava/lang/Object;");
    install_class_archive(
        &mut db,
        "map",
        &[
            ("java/util/Map.class", &map),
            ("java/util/Map$Entry.class", &bytes),
        ],
    );
    let method = entry("java.util.Map$Entry", "get", &["int[][]"]);
    assert!(matched(&db, file, &[method], "java.util.Map$Entry", "get"));
    let wrong = entry("java.util.Map.Entry", "get", &["int[][]"]);
    assert!(!matched(&db, file, &[wrong], "java.util.Map$Entry", "get"));
    let wrong = entry("java.util.Map$Entry", "get", &["int[]"]);
    assert!(!matched(&db, file, &[wrong], "java.util.Map$Entry", "get"));
}

#[test]
fn all_eight_java_primitive_and_array_parameter_erasures_match() {
    let source = r#"
        package p;
        public class Primitives {
            public static void all(
                boolean z, byte b, short s, int i, long j, float f, double d, char c,
                boolean[] za, double[][] da
            ) {}
            void call(boolean[] za, double[][] da) {
                all(true, (byte) 1, (short) 2, 3, 4L, 5.0f, 6.0, 'a', za, da);
            }
        }
    "#;
    let (db, file) = load(source, Language::Java, 17);
    let all = entry(
        "p.Primitives",
        "all",
        &[
            "boolean",
            "byte",
            "short",
            "int",
            "long",
            "float",
            "double",
            "char",
            "boolean[]",
            "double[][]",
        ],
    );
    assert!(matched(&db, file, &[all], "p.Primitives", "all"));
}

#[test]
fn nested_kotlin_mapped_types_diamond_hierarchies_and_non_callable_definitions_resolve_cleanly() {
    const KOTLIN_NESTED: &str = "\
// ===== file: java/util/Map.java =====
package java.util;
public interface Map<K, V> {
    interface Entry<K, V> { K getKey(); }
}
// ===== file: kotlin/collections/Map.kt =====
package kotlin.collections
interface Map<K, out V> {
    interface Entry<out K, out V> { fun getKey(): K }
}
// ===== file: use.kt =====
package p
fun readKey(e: kotlin.collections.Map.Entry<kotlin.String, kotlin.String>) {
    e.getKey()
}
";
    let (kt_db, kt_file) = load(KOTLIN_NESTED, Language::Kotlin, 17);
    let entry_get_key = JdkMethod {
        receiver: Receiver::AnySubtype,
        ..entry("java.util.Map$Entry", "getKey", &[])
    };
    assert!(matched(
        &kt_db,
        kt_file,
        &[entry_get_key],
        "java.util.Map$Entry",
        "getKey"
    ));

    let java_source = r#"
        package p;
        interface Root { int check(); }
        interface Left extends Root {}
        interface Right extends Root {}
        class Diamond implements Left, Right {
            public int check() { return 0; }
        }
        class C {
            int field;
            int run(int local, Diamond d) {
                class LocalSub extends Diamond {}
                Diamond anon = new Diamond() {};
                LocalSub ls = new LocalSub();
                return this.field + local + d.check() + anon.check() + ls.check();
            }
        }
    "#;
    let (db, file) = crate::checks::fixture(java_source, &[crate::checks::OBJECT]);
    assert!(available(db.db(), file, Availability::java(8)));
    let db_ref = db.db();
    let lookup = Lookup::of_file(db_ref, file);
    let mut saw_field = false;
    let mut saw_local = false;
    let mut checked_anon = false;
    for func in vlie_hir_queries::file_functions(db_ref, file) {
        let infer = vlie_inference_bodies::inference(db_ref, func);
        for def in infer.field_resolutions.values() {
            saw_field = true;
            assert!(find_resolved(db_ref, file, &[STRING_IS_EMPTY], def).is_none());
            if let DefKind::Field(member) = def.kind {
                let missing = vlie_hir_queries::MemberId::new(member.owner, 999);
                assert!(lookup.method_name(missing).is_none());
            }
        }
        for def in infer.path_resolutions.values() {
            if matches!(def.kind, DefKind::Local { .. }) {
                saw_local = true;
                assert!(find_resolved(db_ref, file, &[STRING_IS_EMPTY], def).is_none());
            }
        }
        for ty in infer.expr_types.values() {
            if let vlie_type_model::TypeKind::Applied { base, .. } = ty.kind(db_ref)
                && matches!(
                    base.origin(db_ref),
                    vlie_salsa::DeclOrigin::Anonymous { .. }
                )
            {
                checked_anon = true;
                assert!(!declared_below(db_ref, file, *base, "p.Diamond", "check"));
                assert!(declared_below(db_ref, file, *base, "p.Root", "check"));
            }
        }
    }
    assert!(saw_field && saw_local && checked_anon);
}
