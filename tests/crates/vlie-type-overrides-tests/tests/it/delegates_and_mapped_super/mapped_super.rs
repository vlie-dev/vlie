// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `vlie_type_overrides::mapped_super::mapped_java_super_member`.

use super::*;

struct MappedSuperEnv {
    tdb: TestDb,
    kt_file: FileId,
    java_file: FileId,
}

fn m<'a>(access: u16, name: &'a str, desc: &'a str) -> MethodSpec<'a> {
    MethodSpec::new(name, desc).access(access)
}

fn m_sig<'a>(access: u16, name: &'a str, desc: &'a str, sig: &'a str) -> MethodSpec<'a> {
    MethodSpec::new(name, desc).access(access).sig(sig)
}

fn setup_mapped_super_env() -> MappedSuperEnv {
    let pub_abs = ACC_PUBLIC | ACC_ABSTRACT;
    let iface = ACC_PUBLIC | ACC_INTERFACE | ACC_ABSTRACT;
    let stub_iface =
        |name: &str| ClassFileBuilder::build(&ClassSpec::new(name).major(52).access(iface));

    let classes: Vec<(&str, Vec<u8>)> = vec![
        (
            "java/lang/Object",
            ClassFileBuilder::build(
                &ClassSpec::new("java/lang/Object")
                    .major(52)
                    .no_super()
                    .methods(&[m(ACC_PUBLIC, "<init>", "()V")]),
            ),
        ),
        (
            "java/lang/Class",
            ClassFileBuilder::build(
                &ClassSpec::new("java/lang/Class")
                    .major(52)
                    .access(ACC_PUBLIC | ACC_FINAL | ACC_SUPER),
            ),
        ),
        (
            "java/lang/String",
            ClassFileBuilder::build(
                &ClassSpec::new("java/lang/String")
                    .major(52)
                    .access(ACC_PUBLIC | ACC_FINAL | ACC_SUPER)
                    .interfaces(&["java/lang/CharSequence"])
                    .methods(&[
                        m(ACC_PUBLIC, "length", "()I"),
                        m(ACC_PUBLIC, "charAt", "(I)C"),
                        m(ACC_PUBLIC, "getBytes", "()[B"),
                    ]),
            ),
        ),
        (
            "java/lang/CharSequence",
            ClassFileBuilder::build(
                &ClassSpec::new("java/lang/CharSequence")
                    .major(52)
                    .access(iface)
                    .methods(&[
                        m(pub_abs, "length", "()I"),
                        m(pub_abs, "charAt", "(I)C"),
                        m(pub_abs, "subSequence", "(II)Ljava/lang/CharSequence;"),
                        m(ACC_PUBLIC, "chars", "()Ljava/lang/Object;"),
                        m(ACC_PUBLIC, "codePoints", "()Ljava/lang/Object;"),
                        m(ACC_PUBLIC, "isEmpty", "()Z"),
                        m(ACC_PUBLIC, "getItem", "(I)Ljava/lang/String;"),
                    ]),
            ),
        ),
        (
            "java/lang/Comparable",
            ClassFileBuilder::build(
                &ClassSpec::new("java/lang/Comparable")
                    .major(52)
                    .access(iface)
                    .sig("<T:Ljava/lang/Object;>Ljava/lang/Object;")
                    .methods(&[
                        m_sig(pub_abs, "compareTo", "(Ljava/lang/Object;)I", "(TT;)I"),
                        m(ACC_PUBLIC, "extraCompare", "()V"),
                    ]),
            ),
        ),
        (
            "java/lang/Number",
            ClassFileBuilder::build(
                &ClassSpec::new("java/lang/Number")
                    .major(52)
                    .access(ACC_PUBLIC | ACC_ABSTRACT | ACC_SUPER)
                    .methods(&[
                        m(pub_abs, "byteValue", "()B"),
                        m(pub_abs, "shortValue", "()S"),
                        m(pub_abs, "intValue", "()I"),
                        m(pub_abs, "longValue", "()J"),
                        m(pub_abs, "floatValue", "()F"),
                        m(pub_abs, "doubleValue", "()D"),
                        m(ACC_PUBLIC, "extraNum", "()V"),
                    ]),
            ),
        ),
        (
            "java/lang/Enum",
            ClassFileBuilder::build(
                &ClassSpec::new("java/lang/Enum")
                    .major(52)
                    .access(ACC_PUBLIC | ACC_ABSTRACT | ACC_SUPER)
                    .interfaces(&["java/lang/Comparable"])
                    .sig("<E:Ljava/lang/Enum<TE;>;>Ljava/lang/Object;Ljava/lang/Comparable<TE;>;")
                    .methods(&[
                        m(ACC_PUBLIC | ACC_FINAL, "name", "()Ljava/lang/String;"),
                        m(ACC_PUBLIC | ACC_FINAL, "ordinal", "()I"),
                        m(ACC_PUBLIC | ACC_FINAL, "getDeclaringClass", "()Ljava/lang/Class;"),
                    ]),
            ),
        ),
        (
            "java/lang/annotation/Annotation",
            ClassFileBuilder::build(
                &ClassSpec::new("java/lang/annotation/Annotation")
                    .major(52)
                    .access(iface)
                    .methods(&[
                        m(pub_abs, "annotationType", "()Ljava/lang/Class;"),
                        m(ACC_PUBLIC, "extraAnn", "()V"),
                    ]),
            ),
        ),
        (
            "java/lang/Throwable",
            ClassFileBuilder::build(
                &ClassSpec::new("java/lang/Throwable")
                    .major(52)
                    .fields(&[FieldSpec::new("detailMessage", "Ljava/lang/String;")])
                    .methods(&[
                        m(ACC_PUBLIC, "<init>", "()V"),
                        m(ACC_PUBLIC, "getMessage", "()Ljava/lang/String;"),
                        m(ACC_PUBLIC, "getCause", "()Ljava/lang/Throwable;"),
                        m(ACC_PUBLIC, "getStackTrace", "()[Ljava/lang/Object;"),
                        m(ACC_PUBLIC, "initCause", "(Ljava/lang/Throwable;)Ljava/lang/Throwable;"),
                        m(ACC_PUBLIC, "addSuppressed", "(Ljava/lang/Throwable;)V"),
                        m(ACC_PUBLIC, "printStackTrace", "()V"),
                        m(ACC_PUBLIC, "printStackTrace", "(Ljava/lang/String;)V"),
                        m(ACC_PROTECTED, "fillInStackTrace", "()Ljava/lang/Throwable;"),
                        m(ACC_PRIVATE, "secret", "()V"),
                        m(0, "pkgHelper", "()V"),
                        m(ACC_PUBLIC | ACC_STATIC, "staticHelper", "()V"),
                    ]),
            ),
        ),
        (
            "java/lang/Iterable",
            ClassFileBuilder::build(
                &ClassSpec::new("java/lang/Iterable")
                    .major(52)
                    .access(iface)
                    .sig("<T:Ljava/lang/Object;>Ljava/lang/Object;")
                    .methods(&[
                        m(pub_abs, "iterator", "()Ljava/util/Iterator;"),
                        m(ACC_PUBLIC, "forEach", "(Ljava/util/function/Consumer;)V"),
                        m(ACC_PUBLIC, "spliterator", "()Ljava/util/Spliterator;"),
                    ]),
            ),
        ),
        (
            "java/util/Iterator",
            ClassFileBuilder::build(
                &ClassSpec::new("java/util/Iterator")
                    .major(52)
                    .access(iface)
                    .sig("<E:Ljava/lang/Object;>Ljava/lang/Object;")
                    .methods(&[
                        m(pub_abs, "hasNext", "()Z"),
                        m(pub_abs, "next", "()Ljava/lang/Object;"),
                        m(ACC_PUBLIC, "remove", "()V"),
                        m(ACC_PUBLIC, "forEachRemaining", "(Ljava/util/function/Consumer;)V"),
                    ]),
            ),
        ),
        (
            "java/util/Collection",
            ClassFileBuilder::build(
                &ClassSpec::new("java/util/Collection")
                    .major(52)
                    .access(iface)
                    .interfaces(&["java/lang/Iterable"])
                    .sig("<E:Ljava/lang/Object;>Ljava/lang/Object;Ljava/lang/Iterable<TE;>;")
                    .methods(&[
                        m(pub_abs, "size", "()I"),
                        m(pub_abs, "toArray", "()[Ljava/lang/Object;"),
                        m(pub_abs, "toArray", "([Ljava/lang/Object;)[Ljava/lang/Object;"),
                        m_sig(pub_abs, "add", "(Ljava/lang/Object;)Z", "(TE;)Z"),
                        m(pub_abs, "clear", "()V"),
                        m(ACC_PUBLIC, "stream", "()Ljava/util/stream/Stream;"),
                        m(ACC_PUBLIC, "parallelStream", "()Ljava/util/stream/Stream;"),
                        m(ACC_PUBLIC, "spliterator", "()Ljava/util/Spliterator;"),
                        m(ACC_PUBLIC, "removeIf", "(Ljava/util/function/Predicate;)Z"),
                    ]),
            ),
        ),
        (
            "java/util/List",
            ClassFileBuilder::build(
                &ClassSpec::new("java/util/List")
                    .major(52)
                    .access(iface)
                    .interfaces(&["java/util/Collection"])
                    .sig("<E:Ljava/lang/Object;>Ljava/lang/Object;Ljava/util/Collection<TE;>;")
                    .methods(&[
                        m(pub_abs, "size", "()I"),
                        m(pub_abs, "toArray", "()[Ljava/lang/Object;"),
                        m(pub_abs, "toArray", "([Ljava/lang/Object;)[Ljava/lang/Object;"),
                        m_sig(pub_abs, "remove", "(I)Ljava/lang/Object;", "(I)TE;"),
                        m_sig(pub_abs, "get", "(I)Ljava/lang/Object;", "(I)TE;"),
                        m_sig(pub_abs, "add", "(Ljava/lang/Object;)Z", "(TE;)Z"),
                        m(pub_abs, "clear", "()V"),
                        m(ACC_PUBLIC, "spliterator", "()Ljava/util/Spliterator;"),
                        m(ACC_PUBLIC, "replaceAll", "(Ljava/util/function/UnaryOperator;)V"),
                        m(ACC_PUBLIC, "sort", "(Ljava/util/Comparator;)V"),
                        m_sig(ACC_PUBLIC, "addFirst", "(Ljava/lang/Object;)V", "(TE;)V"),
                        m_sig(ACC_PUBLIC, "addLast", "(Ljava/lang/Object;)V", "(TE;)V"),
                        m_sig(ACC_PUBLIC, "removeFirst", "()Ljava/lang/Object;", "()TE;"),
                        m_sig(ACC_PUBLIC, "removeLast", "()Ljava/lang/Object;", "()TE;"),
                    ]),
            ),
        ),
        (
            "java/util/Set",
            ClassFileBuilder::build(
                &ClassSpec::new("java/util/Set")
                    .major(52)
                    .access(iface)
                    .interfaces(&["java/util/Collection"])
                    .sig("<E:Ljava/lang/Object;>Ljava/lang/Object;Ljava/util/Collection<TE;>;")
                    .methods(&[
                        m(pub_abs, "size", "()I"),
                        m(pub_abs, "toArray", "()[Ljava/lang/Object;"),
                        m(pub_abs, "toArray", "([Ljava/lang/Object;)[Ljava/lang/Object;"),
                        m(ACC_PUBLIC, "spliterator", "()Ljava/util/Spliterator;"),
                    ]),
            ),
        ),
        (
            "java/util/Map",
            ClassFileBuilder::build(
                &ClassSpec::new("java/util/Map")
                    .major(52)
                    .access(iface)
                    .sig("<K:Ljava/lang/Object;V:Ljava/lang/Object;>Ljava/lang/Object;")
                    .methods(&[
                        m(pub_abs, "size", "()I"),
                        m(pub_abs, "keySet", "()Ljava/util/Set;"),
                        m(pub_abs, "values", "()Ljava/util/Collection;"),
                        m(pub_abs, "entrySet", "()Ljava/util/Set;"),
                        m_sig(pub_abs, "get", "(Ljava/lang/Object;)Ljava/lang/Object;", "(Ljava/lang/Object;)TV;"),
                        m_sig(pub_abs, "put", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;", "(TK;TV;)TV;"),
                        m(ACC_PUBLIC, "forEach", "(Ljava/util/function/BiConsumer;)V"),
                        m_sig(ACC_PUBLIC, "getOrDefault", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;", "(Ljava/lang/Object;TV;)TV;"),
                        m(ACC_PUBLIC, "computeIfAbsent", "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;"),
                        m(ACC_PUBLIC, "computeIfPresent", "(Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;"),
                        m(ACC_PUBLIC, "compute", "(Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;"),
                        m(ACC_PUBLIC, "merge", "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;"),
                        m(ACC_PUBLIC, "putIfAbsent", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
                        m(ACC_PUBLIC, "replace", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
                        m(ACC_PUBLIC, "replace", "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Z"),
                        m(ACC_PUBLIC, "remove", "(Ljava/lang/Object;Ljava/lang/Object;)Z"),
                        m(ACC_PUBLIC, "replaceAll", "(Ljava/util/function/BiFunction;)V"),
                    ]),
            ),
        ),
        (
            "java/util/Map$Entry",
            ClassFileBuilder::build(
                &ClassSpec::new("java/util/Map$Entry")
                    .major(52)
                    .access(iface)
                    .sig("<K:Ljava/lang/Object;V:Ljava/lang/Object;>Ljava/lang/Object;")
                    .methods(&[
                        m_sig(pub_abs, "getKey", "()Ljava/lang/Object;", "()TK;"),
                        m_sig(pub_abs, "getValue", "()Ljava/lang/Object;", "()TV;"),
                        m_sig(pub_abs, "setValue", "(Ljava/lang/Object;)Ljava/lang/Object;", "(TV;)TV;"),
                        m(ACC_PUBLIC, "extraEntryMethod", "()V"),
                    ]),
            ),
        ),
        (
            "custom/PlainJava",
            ClassFileBuilder::build(
                &ClassSpec::new("custom/PlainJava").major(52).methods(&[
                    m(ACC_PUBLIC, "foo", "()V"),
                    m(ACC_PUBLIC, "bar", "(Ljava/lang/String;)V"),
                ]),
            ),
        ),
        ("java/util/Spliterator", stub_iface("java/util/Spliterator")),
        ("java/util/Comparator", stub_iface("java/util/Comparator")),
        ("java/util/stream/Stream", stub_iface("java/util/stream/Stream")),
        ("java/util/function/Consumer", stub_iface("java/util/function/Consumer")),
        ("java/util/function/Predicate", stub_iface("java/util/function/Predicate")),
        ("java/util/function/UnaryOperator", stub_iface("java/util/function/UnaryOperator")),
        ("java/util/function/Function", stub_iface("java/util/function/Function")),
        ("java/util/function/BiFunction", stub_iface("java/util/function/BiFunction")),
        ("java/util/function/BiConsumer", stub_iface("java/util/function/BiConsumer")),
    ];

    let mut tdb = TestDb::new();
    let (_, kt_file) = tdb.add_kotlin(
        "package kotlin\n\
         interface CharSequence {\n\
             val length: Int\n\
             val isEmpty: Boolean\n\
             val item: String\n\
             fun subSequence(startIndex: Int, endIndex: Int): CharSequence\n\
         }\n\
         interface Comparable<in T> { operator fun compareTo(other: T): Int }\n\
         abstract class Number\n\
         abstract class Enum<E : Enum<E>> : Comparable<E>\n\
         interface Annotation\n\
         final class String : CharSequence\n\
         open class Throwable {\n\
             open val message: String? = null\n\
             open val cause: Throwable? = null\n\
             fun printStackTrace() {}\n\
         }\n",
    );
    tdb.add_kotlin(
        "package kotlin.collections\n\
         interface Iterator<out T> { operator fun hasNext(): Boolean; operator fun next(): T }\n\
         interface MutableIterator<out T> : Iterator<T> { fun remove() }\n\
         interface Iterable<out T> { operator fun iterator(): Iterator<T> }\n\
         interface MutableIterable<out T> : Iterable<T> { override fun iterator(): MutableIterator<T> }\n\
         interface Collection<out E> : Iterable<E> { val size: Int }\n\
         interface MutableCollection<E> : Collection<E>, MutableIterable<E> {\n\
             fun add(element: E): Boolean\n\
             fun clear()\n\
         }\n\
         interface List<out E> : Collection<E> { operator fun get(index: Int): E }\n\
         interface MutableList<E> : List<E>, MutableCollection<E> { override fun add(element: E): Boolean }\n\
         interface Set<out E> : Collection<E>\n\
         interface MutableSet<E> : Set<E>, MutableCollection<E>\n\
         interface Map<K, out V> {\n\
             val size: Int\n\
             operator fun get(key: K): V?\n\
             interface Entry<out K, out V> { val key: K; val value: V }\n\
         }\n\
         interface MutableMap<K, V> : Map<K, V> {\n\
             fun put(key: K, value: V): V?\n\
             interface MutableEntry<K, V> : Map.Entry<K, V> { fun setValue(newValue: V): V }\n\
         }\n",
    );
    tdb.add_kotlin(
        "package custom\n\
         open class PlainKotlin {\n\
             fun bar(s: String) {}\n\
             companion object { fun foo() {} }\n\
         }\n\
         final class FinalKotlin\n",
    );
    let (_, java_file) =
        tdb.add_java("package custom; public class SourceOnlyJava { public void work() {} }");
    install_classes(&mut tdb, &classes);
    tdb.seal_workspace();

    MappedSuperEnv {
        tdb,
        kt_file,
        java_file,
    }
}

#[test]
fn mapped_java_super_member_rejects_invalid_index_non_methods_static_non_visible_and_source_java() {
    let env = setup_mapped_super_env();
    let db = env.tdb.db();
    let view = ClassViewKey::of_file(db, env.kt_file);

    let kt_throwable = class_id(db, view, "kotlin", "Throwable");
    let java_throwable = class_id(db, view, "java.lang", "Throwable");

    assert!(!mapped_java_super_member(
        db,
        view,
        kt_throwable,
        java_throwable,
        999
    ));

    let field_idx = member_index_by_name(db, view, java_throwable, "detailMessage");
    assert!(!mapped_java_super_member(
        db,
        view,
        kt_throwable,
        java_throwable,
        field_idx
    ));

    let ctor_idx = type_decl_in(db, view, java_throwable)
        .members(db)
        .iter()
        .find(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
        .expect("Throwable <init>")
        .member_index;
    assert!(!mapped_java_super_member(
        db,
        view,
        kt_throwable,
        java_throwable,
        ctor_idx
    ));

    for (name, desc) in [
        ("staticHelper", "()V"),
        ("secret", "()V"),
        ("pkgHelper", "()V"),
    ] {
        let idx = member_index_with_desc(db, view, java_throwable, name, desc);
        assert!(
            !mapped_java_super_member(db, view, kt_throwable, java_throwable, idx),
            "{name}"
        );
    }

    // Protected instance methods are visible to Kotlin subclasses.
    let prot_idx = member_index_with_desc(
        db,
        view,
        java_throwable,
        "fillInStackTrace",
        "()Ljava/lang/Throwable;",
    );
    assert!(mapped_java_super_member(
        db,
        view,
        kt_throwable,
        java_throwable,
        prot_idx
    ));

    // Source-only Java class has no JVM bytecode descriptor.
    let plain_kt = class_id(db, view, "custom", "PlainKotlin");
    let src_java = class_id(db, view, "custom", "SourceOnlyJava");
    let work_idx = member_index_by_name(db, view, src_java, "work");
    assert!(!mapped_java_super_member(
        db, view, plain_kt, src_java, work_idx
    ));
}

#[test]
fn mapped_java_super_member_rejects_final_kotlin_classifiers() {
    let env = setup_mapped_super_env();
    let db = env.tdb.db();
    let view = ClassViewKey::of_file(db, env.kt_file);

    let kt_string = class_id(db, view, "kotlin", "String");
    let java_string = class_id(db, view, "java.lang", "String");
    let get_bytes = member_index_with_desc(db, view, java_string, "getBytes", "()[B");
    assert!(!mapped_java_super_member(
        db,
        view,
        kt_string,
        java_string,
        get_bytes
    ));

    let final_kt = class_id(db, view, "custom", "FinalKotlin");
    let plain_java = class_id(db, view, "custom", "PlainJava");
    let foo_idx = member_index_with_desc(db, view, plain_java, "foo", "()V");
    assert!(!mapped_java_super_member(
        db, view, final_kt, plain_java, foo_idx
    ));
}

#[test]
fn mapped_java_super_member_drops_all_special_and_renamed_jdk_signatures() {
    let env = setup_mapped_super_env();
    let db = env.tdb.db();
    let view = ClassViewKey::of_file(db, env.kt_file);

    let check_dropped =
        |kt_pkg: &str, kt_name: &str, j_pkg: &str, j_name: &str, m: &str, d: &str| {
            let kt = class_id(db, view, kt_pkg, kt_name);
            let java = class_id(db, view, j_pkg, j_name);
            let idx = member_index_with_desc(db, view, java, m, d);
            assert!(
                !mapped_java_super_member(db, view, kt, java, idx),
                "{j_pkg}.{j_name}.{m}{d} for {kt_pkg}.{kt_name}"
            );
        };

    for (kt_name, j_name) in [
        ("Collection", "Collection"),
        ("MutableCollection", "Collection"),
        ("List", "List"),
        ("MutableList", "List"),
        ("Set", "Set"),
        ("MutableSet", "Set"),
    ] {
        check_dropped(
            "kotlin.collections",
            kt_name,
            "java.util",
            j_name,
            "toArray",
            "()[Ljava/lang/Object;",
        );
        check_dropped(
            "kotlin.collections",
            kt_name,
            "java.util",
            j_name,
            "toArray",
            "([Ljava/lang/Object;)[Ljava/lang/Object;",
        );
        check_dropped(
            "kotlin.collections",
            kt_name,
            "java.util",
            j_name,
            "size",
            "()I",
        );
    }
    for kt_name in ["List", "MutableList"] {
        check_dropped(
            "kotlin.collections",
            kt_name,
            "java.util",
            "List",
            "remove",
            "(I)Ljava/lang/Object;",
        );
    }
    for kt_name in ["Map", "MutableMap"] {
        check_dropped(
            "kotlin.collections",
            kt_name,
            "java.util",
            "Map",
            "size",
            "()I",
        );
        check_dropped(
            "kotlin.collections",
            kt_name,
            "java.util",
            "Map",
            "keySet",
            "()Ljava/util/Set;",
        );
        check_dropped(
            "kotlin.collections",
            kt_name,
            "java.util",
            "Map",
            "values",
            "()Ljava/util/Collection;",
        );
        check_dropped(
            "kotlin.collections",
            kt_name,
            "java.util",
            "Map",
            "entrySet",
            "()Ljava/util/Set;",
        );
    }
    check_dropped(
        "kotlin",
        "Annotation",
        "java.lang.annotation",
        "Annotation",
        "annotationType",
        "()Ljava/lang/Class;",
    );
    for (m, d) in [
        ("byteValue", "()B"),
        ("shortValue", "()S"),
        ("intValue", "()I"),
        ("longValue", "()J"),
        ("floatValue", "()F"),
        ("doubleValue", "()D"),
    ] {
        check_dropped("kotlin", "Number", "java.lang", "Number", m, d);
    }
    check_dropped(
        "kotlin",
        "CharSequence",
        "java.lang",
        "CharSequence",
        "charAt",
        "(I)C",
    );
    check_dropped(
        "kotlin",
        "CharSequence",
        "java.lang",
        "CharSequence",
        "length",
        "()I",
    );
    check_dropped(
        "kotlin",
        "Enum",
        "java.lang",
        "Enum",
        "name",
        "()Ljava/lang/String;",
    );
    check_dropped("kotlin", "Enum", "java.lang", "Enum", "ordinal", "()I");
}

#[test]
fn mapped_java_super_member_splits_read_only_vs_mutable_collection_list_set_iterable_iterator() {
    let env = setup_mapped_super_env();
    let db = env.tdb.db();
    let view = ClassViewKey::of_file(db, env.kt_file);

    let check_pair = |ro: &str,
                      mu: &str,
                      j_pkg: &str,
                      j_name: &str,
                      m: &str,
                      d: &str,
                      exp_ro: bool,
                      exp_mu: bool| {
        let ro_id = class_id(db, view, "kotlin.collections", ro);
        let mu_id = class_id(db, view, "kotlin.collections", mu);
        let java = class_id(db, view, j_pkg, j_name);
        let idx = member_index_with_desc(db, view, java, m, d);
        assert_eq!(
            mapped_java_super_member(db, view, ro_id, java, idx),
            exp_ro,
            "{ro}.{m}"
        );
        assert_eq!(
            mapped_java_super_member(db, view, mu_id, java, idx),
            exp_mu,
            "{mu}.{m}"
        );
    };

    check_pair(
        "Iterable",
        "MutableIterable",
        "java.lang",
        "Iterable",
        "forEach",
        "(Ljava/util/function/Consumer;)V",
        true,
        false,
    );
    check_pair(
        "Iterable",
        "MutableIterable",
        "java.lang",
        "Iterable",
        "spliterator",
        "()Ljava/util/Spliterator;",
        true,
        false,
    );
    check_pair(
        "Iterator",
        "MutableIterator",
        "java.util",
        "Iterator",
        "forEachRemaining",
        "(Ljava/util/function/Consumer;)V",
        true,
        false,
    );
    check_pair(
        "Iterator",
        "MutableIterator",
        "java.util",
        "Iterator",
        "remove",
        "()V",
        false,
        false,
    );

    check_pair(
        "Collection",
        "MutableCollection",
        "java.util",
        "Collection",
        "stream",
        "()Ljava/util/stream/Stream;",
        true,
        false,
    );
    check_pair(
        "Collection",
        "MutableCollection",
        "java.util",
        "Collection",
        "parallelStream",
        "()Ljava/util/stream/Stream;",
        true,
        false,
    );
    check_pair(
        "Collection",
        "MutableCollection",
        "java.util",
        "Collection",
        "spliterator",
        "()Ljava/util/Spliterator;",
        true,
        false,
    );
    check_pair(
        "Collection",
        "MutableCollection",
        "java.util",
        "Collection",
        "removeIf",
        "(Ljava/util/function/Predicate;)Z",
        false,
        true,
    );

    check_pair(
        "List",
        "MutableList",
        "java.util",
        "List",
        "spliterator",
        "()Ljava/util/Spliterator;",
        true,
        false,
    );
    for (m, d) in [
        ("replaceAll", "(Ljava/util/function/UnaryOperator;)V"),
        ("sort", "(Ljava/util/Comparator;)V"),
        ("addFirst", "(Ljava/lang/Object;)V"),
        ("addLast", "(Ljava/lang/Object;)V"),
        ("removeFirst", "()Ljava/lang/Object;"),
        ("removeLast", "()Ljava/lang/Object;"),
    ] {
        check_pair(
            "List",
            "MutableList",
            "java.util",
            "List",
            m,
            d,
            false,
            true,
        );
    }

    check_pair(
        "Set",
        "MutableSet",
        "java.util",
        "Set",
        "spliterator",
        "()Ljava/util/Spliterator;",
        true,
        false,
    );
}

#[test]
fn mapped_java_super_member_splits_read_only_vs_mutable_map_methods() {
    let env = setup_mapped_super_env();
    let db = env.tdb.db();
    let view = ClassViewKey::of_file(db, env.kt_file);

    let ro_map = class_id(db, view, "kotlin.collections", "Map");
    let mut_map = class_id(db, view, "kotlin.collections", "MutableMap");
    let java_map = class_id(db, view, "java.util", "Map");

    for (m, d) in [
        ("forEach", "(Ljava/util/function/BiConsumer;)V"),
        (
            "getOrDefault",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        ),
    ] {
        let idx = member_index_with_desc(db, view, java_map, m, d);
        assert!(
            mapped_java_super_member(db, view, ro_map, java_map, idx),
            "Map.{m}"
        );
        assert!(
            !mapped_java_super_member(db, view, mut_map, java_map, idx),
            "MutableMap.{m}"
        );
    }

    for (m, d) in [
        (
            "computeIfAbsent",
            "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;",
        ),
        (
            "computeIfPresent",
            "(Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;",
        ),
        (
            "compute",
            "(Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;",
        ),
        (
            "merge",
            "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;",
        ),
        (
            "putIfAbsent",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        ),
        (
            "replace",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        ),
        (
            "replace",
            "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Z",
        ),
        ("remove", "(Ljava/lang/Object;Ljava/lang/Object;)Z"),
        ("replaceAll", "(Ljava/util/function/BiFunction;)V"),
    ] {
        let idx = member_index_with_desc(db, view, java_map, m, d);
        assert!(
            !mapped_java_super_member(db, view, ro_map, java_map, idx),
            "Map.{m}{d}"
        );
        assert!(
            mapped_java_super_member(db, view, mut_map, java_map, idx),
            "MutableMap.{m}{d}"
        );
    }
}

#[test]
fn mapped_java_super_member_filters_methods_owned_by_kotlin_supertypes_and_mutable_counterparts() {
    let env = setup_mapped_super_env();
    let db = env.tdb.db();
    let view = ClassViewKey::of_file(db, env.kt_file);

    let ro_list = class_id(db, view, "kotlin.collections", "List");
    let java_list = class_id(db, view, "java.util", "List");
    // Own (`get`), mutable counterpart (`add` on MutableList), supertype's mutable counterpart (`clear` on MutableCollection).
    for (m, d) in [
        ("get", "(I)Ljava/lang/Object;"),
        ("add", "(Ljava/lang/Object;)Z"),
        ("clear", "()V"),
    ] {
        let idx = member_index_with_desc(db, view, java_list, m, d);
        assert!(
            !mapped_java_super_member(db, view, ro_list, java_list, idx),
            "List.{m}"
        );
    }

    // Map.Entry resolves counterpart MutableMap.MutableEntry.
    let ro_map = class_id(db, view, "kotlin.collections", "Map");
    let mut_map = class_id(db, view, "kotlin.collections", "MutableMap");
    let ro_entry = declared_nested_type_id_in(db, view, ro_map, "Entry").expect("Map.Entry");
    let mut_entry =
        declared_nested_type_id_in(db, view, mut_map, "MutableEntry").expect("MutableEntry");
    let java_map = class_id(db, view, "java.util", "Map");
    let java_entry =
        declared_nested_type_id_in(db, view, java_map, "Entry").expect("java.util.Map.Entry");

    let set_val = member_index_with_desc(
        db,
        view,
        java_entry,
        "setValue",
        "(Ljava/lang/Object;)Ljava/lang/Object;",
    );
    assert!(!mapped_java_super_member(
        db, view, ro_entry, java_entry, set_val
    ));
    let extra_entry = member_index_with_desc(db, view, java_entry, "extraEntryMethod", "()V");
    assert!(mapped_java_super_member(
        db,
        view,
        ro_entry,
        java_entry,
        extra_entry
    ));
    assert!(!mapped_java_super_member(
        db,
        view,
        mut_entry,
        java_entry,
        extra_entry
    ));

    // Overloaded Throwable.printStackTrace: 0-arg is declared on Kotlin Throwable, 1-arg is not.
    let kt_throwable = class_id(db, view, "kotlin", "Throwable");
    let java_throwable = class_id(db, view, "java.lang", "Throwable");
    let pst0 = member_index_with_desc(db, view, java_throwable, "printStackTrace", "()V");
    let pst1 = member_index_with_desc(
        db,
        view,
        java_throwable,
        "printStackTrace",
        "(Ljava/lang/String;)V",
    );
    assert!(!mapped_java_super_member(
        db,
        view,
        kt_throwable,
        java_throwable,
        pst0
    ));
    assert!(mapped_java_super_member(
        db,
        view,
        kt_throwable,
        java_throwable,
        pst1
    ));
}

#[test]
fn mapped_java_super_member_filters_java_getters_matching_kotlin_properties_only_when_zero_arg() {
    let env = setup_mapped_super_env();
    let db = env.tdb.db();
    let view = ClassViewKey::of_file(db, env.kt_file);

    let kt_throwable = class_id(db, view, "kotlin", "Throwable");
    let java_throwable = class_id(db, view, "java.lang", "Throwable");
    assert!(!mapped_java_super_member(
        db,
        view,
        kt_throwable,
        java_throwable,
        member_index_with_desc(
            db,
            view,
            java_throwable,
            "getMessage",
            "()Ljava/lang/String;"
        ),
    ));
    assert!(!mapped_java_super_member(
        db,
        view,
        kt_throwable,
        java_throwable,
        member_index_with_desc(
            db,
            view,
            java_throwable,
            "getCause",
            "()Ljava/lang/Throwable;"
        ),
    ));
    assert!(mapped_java_super_member(
        db,
        view,
        kt_throwable,
        java_throwable,
        member_index_with_desc(
            db,
            view,
            java_throwable,
            "getStackTrace",
            "()[Ljava/lang/Object;"
        ),
    ));

    let ro_entry = declared_nested_type_id_in(
        db,
        view,
        class_id(db, view, "kotlin.collections", "Map"),
        "Entry",
    )
    .expect("Map.Entry");
    let java_entry =
        declared_nested_type_id_in(db, view, class_id(db, view, "java.util", "Map"), "Entry")
            .expect("java.util.Map.Entry");
    assert!(!mapped_java_super_member(
        db,
        view,
        ro_entry,
        java_entry,
        member_index_with_desc(db, view, java_entry, "getKey", "()Ljava/lang/Object;"),
    ));
    assert!(!mapped_java_super_member(
        db,
        view,
        ro_entry,
        java_entry,
        member_index_with_desc(db, view, java_entry, "getValue", "()Ljava/lang/Object;"),
    ));

    // `isEmpty()` matches `val isEmpty`; `getItem(int)` takes a parameter so `val item` does not suppress it.
    let kt_cs = class_id(db, view, "kotlin", "CharSequence");
    let java_cs = class_id(db, view, "java.lang", "CharSequence");
    assert!(!mapped_java_super_member(
        db,
        view,
        kt_cs,
        java_cs,
        member_index_with_desc(db, view, java_cs, "isEmpty", "()Z"),
    ));
    assert!(mapped_java_super_member(
        db,
        view,
        kt_cs,
        java_cs,
        member_index_with_desc(db, view, java_cs, "getItem", "(I)Ljava/lang/String;"),
    ));
}

#[test]
fn mapped_java_super_member_handles_non_collection_mapped_types_non_mapped_and_java_vs_kotlin_view()
{
    let env = setup_mapped_super_env();
    let db = env.tdb.db();
    let kt_view = ClassViewKey::of_file(db, env.kt_file);
    let java_view = ClassViewKey::of_file(db, env.java_file);

    let kt_cs = class_id(db, kt_view, "kotlin", "CharSequence");
    let java_cs = class_id(db, kt_view, "java.lang", "CharSequence");
    let chars_idx = member_index_with_desc(db, kt_view, java_cs, "chars", "()Ljava/lang/Object;");
    let cp_idx = member_index_with_desc(db, kt_view, java_cs, "codePoints", "()Ljava/lang/Object;");
    let subseq_idx = member_index_with_desc(
        db,
        kt_view,
        java_cs,
        "subSequence",
        "(II)Ljava/lang/CharSequence;",
    );
    assert!(mapped_java_super_member(
        db, kt_view, kt_cs, java_cs, chars_idx
    ));
    assert!(mapped_java_super_member(
        db, kt_view, kt_cs, java_cs, cp_idx
    ));
    assert!(!mapped_java_super_member(
        db, kt_view, kt_cs, java_cs, subseq_idx
    ));
    assert!(mapped_java_super_member(
        db, java_view, kt_cs, java_cs, chars_idx
    ));

    let kt_cmp = class_id(db, kt_view, "kotlin", "Comparable");
    let java_cmp = class_id(db, kt_view, "java.lang", "Comparable");
    assert!(!mapped_java_super_member(
        db,
        kt_view,
        kt_cmp,
        java_cmp,
        member_index_with_desc(db, kt_view, java_cmp, "compareTo", "(Ljava/lang/Object;)I"),
    ));
    assert!(mapped_java_super_member(
        db,
        kt_view,
        kt_cmp,
        java_cmp,
        member_index_with_desc(db, kt_view, java_cmp, "extraCompare", "()V"),
    ));

    let kt_enum = class_id(db, kt_view, "kotlin", "Enum");
    let java_enum = class_id(db, kt_view, "java.lang", "Enum");
    assert!(mapped_java_super_member(
        db,
        kt_view,
        kt_enum,
        java_enum,
        member_index_with_desc(
            db,
            kt_view,
            java_enum,
            "getDeclaringClass",
            "()Ljava/lang/Class;"
        ),
    ));

    let kt_num = class_id(db, kt_view, "kotlin", "Number");
    let java_num = class_id(db, kt_view, "java.lang", "Number");
    assert!(mapped_java_super_member(
        db,
        kt_view,
        kt_num,
        java_num,
        member_index_with_desc(db, kt_view, java_num, "extraNum", "()V"),
    ));

    let kt_ann = class_id(db, kt_view, "kotlin", "Annotation");
    let java_ann = class_id(db, kt_view, "java.lang.annotation", "Annotation");
    assert!(mapped_java_super_member(
        db,
        kt_view,
        kt_ann,
        java_ann,
        member_index_with_desc(db, kt_view, java_ann, "extraAnn", "()V"),
    ));

    // Non-mapped open class: companion `foo()` does not suppress instance `foo()`, declared `bar(String)` does.
    let plain_kt = class_id(db, kt_view, "custom", "PlainKotlin");
    let plain_java = class_id(db, kt_view, "custom", "PlainJava");
    assert!(mapped_java_super_member(
        db,
        kt_view,
        plain_kt,
        plain_java,
        member_index_with_desc(db, kt_view, plain_java, "foo", "()V"),
    ));
    assert!(!mapped_java_super_member(
        db,
        kt_view,
        plain_kt,
        plain_java,
        member_index_with_desc(db, kt_view, plain_java, "bar", "(Ljava/lang/String;)V"),
    ));
}
