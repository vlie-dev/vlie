// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Kotlin and JVM names of one type. The rows are Kotlin's documented
//! mapped types, and the shown Java members and the override signatures are
//! those that kotlinc 2.4 accepts and rejects.

use std::collections::BTreeSet;

use vlie_core::{FileId, TargetPlatform};
use vlie_declaration_types::{
    is_kotlin_mapped_type, is_serializable_builtin, jvm_mapped_name, mapped_java_super_signature,
    same_mapped_type, shown_java_members,
};
use vlie_metadata_kotlin::{kotlin_inherited_name, kotlin_mapped_name};
use vlie_salsa::{Db, DeclOrigin, FqName, TestDb, TypeId};

const JVM: [TargetPlatform; 2] = [TargetPlatform::Jvm, TargetPlatform::Android];
const OTHER: [TargetPlatform; 4] = [
    TargetPlatform::Common,
    TargetPlatform::Js,
    TargetPlatform::Native,
    TargetPlatform::Wasm,
];

/// A Java type, its Kotlin type and the mutable Kotlin type of a collection.
type Row = (&'static str, &'static str, Option<&'static str>);

const TABLE: [Row; 17] = [
    ("java.lang.Object", "kotlin.Any", None),
    ("java.lang.Cloneable", "kotlin.Cloneable", None),
    ("java.lang.Comparable", "kotlin.Comparable", None),
    ("java.lang.Enum", "kotlin.Enum", None),
    ("java.lang.annotation.Annotation", "kotlin.Annotation", None),
    ("java.lang.CharSequence", "kotlin.CharSequence", None),
    ("java.lang.String", "kotlin.String", None),
    ("java.lang.Number", "kotlin.Number", None),
    ("java.lang.Throwable", "kotlin.Throwable", None),
    (
        "java.util.Iterator",
        "kotlin.collections.Iterator",
        Some("kotlin.collections.MutableIterator"),
    ),
    (
        "java.lang.Iterable",
        "kotlin.collections.Iterable",
        Some("kotlin.collections.MutableIterable"),
    ),
    (
        "java.util.Collection",
        "kotlin.collections.Collection",
        Some("kotlin.collections.MutableCollection"),
    ),
    (
        "java.util.Set",
        "kotlin.collections.Set",
        Some("kotlin.collections.MutableSet"),
    ),
    (
        "java.util.List",
        "kotlin.collections.List",
        Some("kotlin.collections.MutableList"),
    ),
    (
        "java.util.ListIterator",
        "kotlin.collections.ListIterator",
        Some("kotlin.collections.MutableListIterator"),
    ),
    (
        "java.util.Map",
        "kotlin.collections.Map",
        Some("kotlin.collections.MutableMap"),
    ),
    (
        "java.util.Map.Entry",
        "kotlin.collections.Map.Entry",
        Some("kotlin.collections.MutableMap.MutableEntry"),
    ),
];

const BOXED: [(&str, &str); 8] = [
    ("java.lang.Byte", "kotlin.Byte"),
    ("java.lang.Short", "kotlin.Short"),
    ("java.lang.Integer", "kotlin.Int"),
    ("java.lang.Long", "kotlin.Long"),
    ("java.lang.Character", "kotlin.Char"),
    ("java.lang.Float", "kotlin.Float"),
    ("java.lang.Double", "kotlin.Double"),
    ("java.lang.Boolean", "kotlin.Boolean"),
];

/// Names next to a row that no row holds.
const UNMAPPED: [&str; 24] = [
    "",
    "Any",
    "List",
    "a.List",
    "kotlin.List",
    "kotlin.Any.Inner",
    "kotlin.any",
    "kotlin.Array",
    "kotlin.IntArray",
    "kotlin.Unit",
    "kotlin.UInt",
    "kotlin.Error",
    "kotlin.collections.Any",
    "kotlin.collections.Entry",
    "kotlin.collections.ArrayList",
    "kotlin.collections.Map$Entry",
    "kotlin.collections.Map.MutableEntry",
    "kotlin.collections.MutableMap.Entry",
    "kotlin.collections.MutableMapEntry",
    "kotlin.sequences.Sequence",
    "java.util.ArrayList",
    "java.lang.Void",
    "java.io.Serializable",
    "java.util.stream.Stream",
];

fn kotlin_names() -> impl Iterator<Item = (&'static str, &'static str)> {
    TABLE.into_iter().flat_map(|(jvm, kotlin, mutable)| {
        std::iter::once((kotlin, jvm)).chain(mutable.map(|name| (name, jvm)))
    })
}

/// The class with the qualified `name`: its package is what comes before the
/// first capitalized segment.
fn type_id<'db>(db: &'db dyn Db, origin: DeclOrigin, name: &str) -> TypeId<'db> {
    let segments: Vec<&str> = name.split('.').collect();
    let class = segments
        .iter()
        .position(|segment| segment.starts_with(char::is_uppercase))
        .unwrap_or(segments.len() - 1);
    let (package, path) = segments.split_at(class);
    TypeId::new(db, origin, FqName::from_segments(&package.join("."), path))
}

#[test]
fn every_row_of_the_mapped_type_table_holds_in_both_directions() {
    for (jvm, kotlin, mutable) in TABLE {
        assert_eq!(kotlin_mapped_name(jvm), Some(kotlin), "{jvm}");
        assert_eq!(
            kotlin_inherited_name(jvm),
            Some(mutable.unwrap_or(kotlin)),
            "{jvm}"
        );
        for platform in JVM {
            assert_eq!(jvm_mapped_name(jvm, platform), jvm, "{platform:?}");
        }
    }
    for (kotlin, jvm) in kotlin_names() {
        for platform in JVM {
            assert_eq!(jvm_mapped_name(kotlin, platform), jvm, "{platform:?}");
        }
        for platform in OTHER {
            assert_eq!(jvm_mapped_name(kotlin, platform), kotlin, "{platform:?}");
        }
        assert_eq!(kotlin_mapped_name(kotlin), None, "{kotlin}");
    }
    let jvm: BTreeSet<&str> = TABLE.iter().map(|(jvm, ..)| *jvm).collect();
    assert_eq!(jvm.len(), TABLE.len(), "two rows never share a Java type");
}

#[test]
fn a_name_outside_the_table_maps_to_nothing() {
    for name in UNMAPPED {
        for platform in JVM.into_iter().chain(OTHER) {
            assert_eq!(jvm_mapped_name(name, platform), name, "{platform:?}");
        }
        assert_eq!(kotlin_mapped_name(name), None, "{name}");
        assert_eq!(kotlin_inherited_name(name), None, "{name}");
    }
    // A wrapper class is a Kotlin value type, which the primitive decides.
    for (jvm, kotlin) in BOXED {
        assert_eq!(jvm_mapped_name(kotlin, TargetPlatform::Jvm), kotlin);
        assert_eq!(kotlin_mapped_name(jvm), None, "{jvm}");
    }
}

/// `kotlin.Int` is `java.lang.Integer` as well, and a function type's class
/// is the JVM interface of the same arity, beside the rows of the table.
#[test]
fn one_type_has_exactly_its_own_kotlin_and_jvm_names() {
    let db = TestDb::new();
    let db = db.db();
    let functions: Vec<(String, String)> = (0..=22)
        .map(|arity| {
            (
                format!("kotlin.Function{arity}"),
                format!("kotlin.jvm.functions.Function{arity}"),
            )
        })
        .collect();
    let mut pairs: Vec<(&str, &str)> = functions
        .iter()
        .map(|(kotlin, jvm)| (kotlin.as_str(), jvm.as_str()))
        .collect();
    for pair in kotlin_names().chain(BOXED.map(|(jvm, kotlin)| (kotlin, jvm))) {
        pairs.push(pair);
    }
    let id = |name: &str| type_id(db, DeclOrigin::Bytecode, name);
    for &(kotlin, own) in &pairs {
        for &(_, jvm) in &pairs {
            for (a, b) in [(kotlin, jvm), (jvm, kotlin)] {
                assert_eq!(
                    same_mapped_type(db, TargetPlatform::Jvm, id(a), id(b)),
                    own == jvm,
                    "{a} and {b}"
                );
            }
        }
        for &(other, _) in &pairs {
            assert_eq!(
                same_mapped_type(db, TargetPlatform::Jvm, id(kotlin), id(other)),
                kotlin == other,
                "two Kotlin names: {kotlin} and {other}"
            );
        }
        assert!(same_mapped_type(
            db,
            TargetPlatform::Android,
            id(kotlin),
            id(own)
        ));
        for platform in OTHER {
            assert!(
                !same_mapped_type(db, platform, id(kotlin), id(own)),
                "{kotlin} on {platform:?}"
            );
            assert!(same_mapped_type(db, platform, id(kotlin), id(kotlin)));
        }
    }
}

#[test]
fn a_name_that_only_resembles_a_mapped_one_is_another_type() {
    let db = TestDb::new();
    let db = db.db();
    let id = |name: &str| type_id(db, DeclOrigin::Bytecode, name);
    for (a, b) in [
        ("a.List", "java.util.List"),
        ("List", "java.util.List"),
        ("a.kotlin.Int", "java.lang.Integer"),
        ("kotlin.collections.Int", "java.lang.Integer"),
        ("a.Function1", "kotlin.jvm.functions.Function1"),
        (
            "kotlin.reflect.KFunction1",
            "kotlin.jvm.functions.Function1",
        ),
        (
            "kotlin.coroutines.SuspendFunction1",
            "kotlin.jvm.functions.Function1",
        ),
        ("kotlin.Function1", "a.Function1"),
        ("kotlin.Function1", "kotlin.jvm.functions.Function10"),
        ("kotlin.Function0", "kotlin.jvm.functions.FunctionN"),
        ("kotlin.Lazy", "kotlin.jvm.functions.Lazy"),
        ("java.util.Map.Entry", "java.util.Map"),
        ("kotlin.UInt", "java.lang.Integer"),
    ] {
        for (a, b) in [(a, b), (b, a)] {
            assert!(
                !same_mapped_type(db, TargetPlatform::Jvm, id(a), id(b)),
                "{a} and {b}"
            );
        }
    }
    // A source class of the same name is another declaration, and a mapped
    // pair is one type whichever of them has source.
    let source = DeclOrigin::Source(FileId::new(7));
    let own_list = type_id(db, source, "kotlin.collections.List");
    assert!(!same_mapped_type(
        db,
        TargetPlatform::Jvm,
        own_list,
        id("kotlin.collections.List")
    ));
    assert!(same_mapped_type(
        db,
        TargetPlatform::Jvm,
        own_list,
        id("java.util.List")
    ));
}

#[test]
fn only_the_kotlin_side_of_a_row_is_a_mapped_kotlin_type() {
    let db = TestDb::new();
    let db = db.db();
    let id = |name: &str| type_id(db, DeclOrigin::Bytecode, name);
    for (kotlin, jvm) in kotlin_names() {
        for platform in JVM {
            assert!(is_kotlin_mapped_type(db, platform, id(kotlin)), "{kotlin}");
            assert!(!is_kotlin_mapped_type(db, platform, id(jvm)), "{jvm}");
        }
        for platform in OTHER {
            assert!(!is_kotlin_mapped_type(db, platform, id(kotlin)), "{kotlin}");
        }
    }
    for name in [
        "List",
        "a.List",
        "kotlin.Array",
        "kotlin.sequences.Sequence",
    ] {
        assert!(
            !is_kotlin_mapped_type(db, TargetPlatform::Jvm, id(name)),
            "{name}"
        );
    }
}

/// kotlinc 2.4.20 compiles a call of each listed member and reports an
/// unresolved reference for each of `HIDDEN`.
#[test]
fn a_mapped_type_shows_the_java_members_kotlinc_resolves() {
    const SHOWN: [(&str, &str, &[&str]); 9] = [
        ("kotlin", "CharSequence", &["chars", "codePoints"]),
        (
            "kotlin",
            "Throwable",
            &[
                "addSuppressed",
                "fillInStackTrace",
                "getLocalizedMessage",
                "getStackTrace",
                "getSuppressed",
                "initCause",
                "printStackTrace",
                "setStackTrace",
            ],
        ),
        (
            "kotlin.collections",
            "Iterable",
            &["forEach", "spliterator"],
        ),
        ("kotlin.collections", "Iterator", &["forEachRemaining"]),
        (
            "kotlin.collections",
            "Collection",
            &["parallelStream", "spliterator", "stream"],
        ),
        ("kotlin.collections", "MutableCollection", &["removeIf"]),
        (
            "kotlin.collections",
            "MutableList",
            &[
                "addFirst",
                "addLast",
                "removeFirst",
                "removeLast",
                "replaceAll",
            ],
        ),
        ("kotlin.collections", "Map", &["forEach", "getOrDefault"]),
        (
            "kotlin.collections",
            "MutableMap",
            &[
                "compute",
                "computeIfAbsent",
                "computeIfPresent",
                "merge",
                "putIfAbsent",
                "remove",
                "replace",
                "replaceAll",
            ],
        ),
    ];
    const HIDDEN: [(&str, &str, &[&str]); 9] = [
        ("kotlin", "CharSequence", &["charAt"]),
        ("kotlin", "String", &["getBytes", "concat", "isLatin1"]),
        ("kotlin", "Number", &["intValue"]),
        (
            "kotlin",
            "Enum",
            &["getDeclaringClass", "describeConstable"],
        ),
        ("kotlin", "Annotation", &["annotationType"]),
        ("kotlin.collections", "Collection", &["removeIf", "toArray"]),
        ("kotlin.collections", "List", &["replaceAll", "addFirst"]),
        ("kotlin.collections", "MutableList", &["sort", "reversed"]),
        (
            "kotlin.collections",
            "Map",
            &["computeIfAbsent", "putIfAbsent", "keySet", "entrySet"],
        ),
    ];
    for (package, class, members) in SHOWN {
        assert_eq!(shown_java_members(package, class), members, "{class}");
    }
    for (package, class, members) in HIDDEN {
        let shown = shown_java_members(package, class);
        for member in members {
            assert!(!shown.contains(member), "{class}.{member}");
        }
    }
    let listed: BTreeSet<String> = SHOWN
        .iter()
        .map(|(package, class, _)| format!("{package}.{class}"))
        .collect();
    for name in kotlin_names()
        .map(|(kotlin, _)| kotlin)
        .chain(TABLE.iter().map(|(jvm, ..)| *jvm))
        .chain(["kotlin.Map", "a.Map", "kotlin.collections.CharSequence"])
        .filter(|name| !listed.contains(*name))
    {
        let (package, class) = name.rsplit_once('.').expect("a qualified name");
        assert!(shown_java_members(package, class).is_empty(), "{name}");
    }
}

/// A Java signature of a mapped class, and the Kotlin types it maps to.
type Signature = (&'static str, &'static str, &'static str);

fn versions(jvm: &str) -> (&'static str, Option<&'static str>) {
    let (_, kotlin, mutable) = TABLE
        .into_iter()
        .find(|(name, ..)| *name == jvm)
        .expect("a mapped class");
    (kotlin, mutable)
}

fn scopes_with((java, name, desc): Signature) -> Vec<&'static str> {
    let (kotlin, mutable) = versions(java);
    std::iter::once(kotlin)
        .chain(mutable)
        .filter(|kotlin| mapped_java_super_signature(kotlin, java, name, desc))
        .collect()
}

/// Kotlin declares `size`, `get`, `toInt` or `removeAt` for these, or leaves
/// them out altogether, as it does `toArray`.
#[test]
fn a_renamed_or_dropped_java_signature_is_in_no_mapped_scope() {
    const OBJECTS: &str = "([Ljava/lang/Object;)[Ljava/lang/Object;";
    const GONE: [Signature; 25] = [
        ("java.util.Collection", "toArray", "()[Ljava/lang/Object;"),
        ("java.util.List", "toArray", "()[Ljava/lang/Object;"),
        ("java.util.Set", "toArray", "()[Ljava/lang/Object;"),
        ("java.util.Collection", "toArray", OBJECTS),
        ("java.util.List", "toArray", OBJECTS),
        ("java.util.Set", "toArray", OBJECTS),
        (
            "java.lang.annotation.Annotation",
            "annotationType",
            "()Ljava/lang/Class;",
        ),
        ("java.lang.Number", "byteValue", "()B"),
        ("java.lang.Number", "shortValue", "()S"),
        ("java.lang.Number", "intValue", "()I"),
        ("java.lang.Number", "longValue", "()J"),
        ("java.lang.Number", "floatValue", "()F"),
        ("java.lang.Number", "doubleValue", "()D"),
        ("java.util.List", "remove", "(I)Ljava/lang/Object;"),
        ("java.lang.CharSequence", "charAt", "(I)C"),
        ("java.lang.CharSequence", "length", "()I"),
        ("java.lang.Enum", "name", "()Ljava/lang/String;"),
        ("java.lang.Enum", "ordinal", "()I"),
        ("java.util.Collection", "size", "()I"),
        ("java.util.List", "size", "()I"),
        ("java.util.Set", "size", "()I"),
        ("java.util.Map", "size", "()I"),
        ("java.util.Map", "keySet", "()Ljava/util/Set;"),
        ("java.util.Map", "values", "()Ljava/util/Collection;"),
        ("java.util.Map", "entrySet", "()Ljava/util/Set;"),
    ];
    for signature in GONE {
        assert!(scopes_with(signature).is_empty(), "{signature:?}");
    }
}

/// The signatures that write to a collection, as kotlinc lists them.
#[test]
fn a_mutating_java_signature_is_in_the_mutable_scope_alone() {
    const MAP: &str = "java.util.Map";
    const LIST: &str = "java.util.List";
    const BI_FUNCTION: &str =
        "(Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;";
    const TWO_TO_OBJECT: &str = "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;";
    const MUTATING: [Signature; 16] = [
        (
            "java.util.Collection",
            "removeIf",
            "(Ljava/util/function/Predicate;)Z",
        ),
        (LIST, "replaceAll", "(Ljava/util/function/UnaryOperator;)V"),
        (LIST, "sort", "(Ljava/util/Comparator;)V"),
        (LIST, "addFirst", "(Ljava/lang/Object;)V"),
        (LIST, "addLast", "(Ljava/lang/Object;)V"),
        (LIST, "removeFirst", "()Ljava/lang/Object;"),
        (LIST, "removeLast", "()Ljava/lang/Object;"),
        (
            MAP,
            "computeIfAbsent",
            "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;",
        ),
        (MAP, "computeIfPresent", BI_FUNCTION),
        (MAP, "compute", BI_FUNCTION),
        (
            MAP,
            "merge",
            "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;",
        ),
        (MAP, "putIfAbsent", TWO_TO_OBJECT),
        (MAP, "remove", "(Ljava/lang/Object;Ljava/lang/Object;)Z"),
        (MAP, "replaceAll", "(Ljava/util/function/BiFunction;)V"),
        (MAP, "replace", TWO_TO_OBJECT),
        (
            MAP,
            "replace",
            "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Z",
        ),
    ];
    for signature in MUTATING {
        let (_, mutable) = versions(signature.0);
        assert_eq!(
            scopes_with(signature),
            Vec::from_iter(mutable),
            "{signature:?}"
        );
    }
}

/// The mutable type inherits these from the read-only one. Each is one step
/// away from a signature the other two lists hold: another descriptor,
/// another name or another class.
#[test]
fn any_other_java_signature_is_in_the_read_only_scope_alone() {
    const READING: [Signature; 20] = [
        (
            "java.util.Collection",
            "toArray",
            "(Ljava/util/function/IntFunction;)[Ljava/lang/Object;",
        ),
        (
            "java.util.Collection",
            "stream",
            "()Ljava/util/stream/Stream;",
        ),
        ("java.util.Collection", "size", "()J"),
        ("java.util.List", "getFirst", "()Ljava/lang/Object;"),
        ("java.util.List", "getLast", "()Ljava/lang/Object;"),
        ("java.util.List", "reversed", "()Ljava/util/List;"),
        ("java.util.List", "remove", "(J)Ljava/lang/Object;"),
        ("java.util.List", "removeFirst", "()Z"),
        ("java.util.List", "addFirst", "(Ljava/lang/Object;)Z"),
        ("java.util.Set", "spliterator", "()Ljava/util/Spliterator;"),
        (
            "java.util.Map",
            "forEach",
            "(Ljava/util/function/BiConsumer;)V",
        ),
        (
            "java.util.Map",
            "getOrDefault",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        ),
        (
            "java.util.Map",
            "remove",
            "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
        ),
        (
            "java.util.Iterator",
            "forEachRemaining",
            "(Ljava/util/function/Consumer;)V",
        ),
        (
            "java.lang.Iterable",
            "forEach",
            "(Ljava/util/function/Consumer;)V",
        ),
        (
            "java.lang.CharSequence",
            "chars",
            "()Ljava/util/stream/IntStream;",
        ),
        ("java.lang.CharSequence", "charAt", "(J)C"),
        ("java.lang.Number", "intValue", "()J"),
        ("java.lang.Enum", "getDeclaringClass", "()Ljava/lang/Class;"),
        ("java.lang.Throwable", "printStackTrace", "()V"),
    ];
    for signature in READING {
        let (kotlin, _) = versions(signature.0);
        assert_eq!(scopes_with(signature), [kotlin], "{signature:?}");
    }
}

/// The JVM classes of these are `Serializable`, and every array is (JLS
/// 4.10.3). No collection interface is, and `kotlin.UInt` is a class of its
/// own.
#[test]
fn a_builtin_whose_jvm_class_is_serializable_is_recognized_in_its_package() {
    for class in [
        "String",
        "Number",
        "Enum",
        "Throwable",
        "Boolean",
        "Byte",
        "Short",
        "Int",
        "Long",
        "Float",
        "Double",
        "Char",
        "Array",
        "BooleanArray",
        "ByteArray",
        "ShortArray",
        "IntArray",
        "LongArray",
        "FloatArray",
        "DoubleArray",
        "CharArray",
    ] {
        assert!(is_serializable_builtin("kotlin", class), "{class}");
        for package in ["", "a", "kotlin.collections", "java.lang"] {
            assert!(
                !is_serializable_builtin(package, class),
                "{package}.{class}"
            );
        }
    }
    for class in [
        "",
        "Any",
        "CharSequence",
        "Comparable",
        "Cloneable",
        "Annotation",
        "Nothing",
        "Unit",
        "UInt",
        "UIntArray",
        "StringArray",
        "ArrayArray",
        "IntArrayArray",
        "int",
        "Integer",
    ] {
        assert!(!is_serializable_builtin("kotlin", class), "{class}");
    }
}
