// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin-to-JVM mapped types, member visibility overrides on mapped
//! supertypes, and builtin `Serializable` checks.

use vlie_salsa::{Db, FqName, TypeId};

/// `fqn` as the JVM type it denotes — the Kotlin specification's *mapped
/// types*.
///
/// `kotlin.collections.List` and `java.util.List` are the same type: Kotlin's
/// name is what source writes, the JVM's is what a Java signature carries, and
/// a value crosses between them with no conversion. They are nevertheless
/// distinct declarations with distinct `TypeId`s, so anything comparing two
/// types nominally has to canonicalize first or it decides that
/// `java.util.List<T>` is unrelated to `kotlin.collections.List<String>` —
/// which is how a Kotlin target type stopped informing a Java-declared generic
/// call (`val a: List<String> = anyList()` inferred `List<error>`).
///
/// Canonicalizing *to the JVM name* rather than to Kotlin's is what makes the
/// read-only/mutable pair work: `List` and `MutableList` both denote
/// `java.util.List`, and a Java `List` satisfies either — exactly Kotlin's own
/// rule for a platform type. The Kotlin subtype relation keeps the two Kotlin
/// names apart. A name that is not mapped is returned unchanged.
pub fn jvm_mapped_name(fqn: &str, platform: vlie_core::TargetPlatform) -> &str {
    if !platform.uses_jvm() {
        return fqn;
    }
    match fqn {
        "kotlin.Any" => "java.lang.Object",
        "kotlin.String" => "java.lang.String",
        "kotlin.CharSequence" => "java.lang.CharSequence",
        "kotlin.Comparable" => "java.lang.Comparable",
        "kotlin.Number" => "java.lang.Number",
        "kotlin.Throwable" => "java.lang.Throwable",
        "kotlin.Cloneable" => "java.lang.Cloneable",
        "kotlin.Annotation" => "java.lang.annotation.Annotation",
        "kotlin.Enum" => "java.lang.Enum",
        "kotlin.collections.Iterable" | "kotlin.collections.MutableIterable" => {
            "java.lang.Iterable"
        }
        "kotlin.collections.Collection" | "kotlin.collections.MutableCollection" => {
            "java.util.Collection"
        }
        "kotlin.collections.List" | "kotlin.collections.MutableList" => "java.util.List",
        "kotlin.collections.Set" | "kotlin.collections.MutableSet" => "java.util.Set",
        "kotlin.collections.Map" | "kotlin.collections.MutableMap" => "java.util.Map",
        "kotlin.collections.Map.Entry" | "kotlin.collections.MutableMap.MutableEntry" => {
            "java.util.Map.Entry"
        }
        "kotlin.collections.Iterator" | "kotlin.collections.MutableIterator" => {
            "java.util.Iterator"
        }
        "kotlin.collections.ListIterator" | "kotlin.collections.MutableListIterator" => {
            "java.util.ListIterator"
        }
        other => other,
    }
}

/// The members of its Java class the mapped Kotlin type `package.class` shows
/// Kotlin, which it doesn't declare itself: a `MutableMap` shows
/// `java.util.Map.computeIfAbsent`. A member that isn't listed is hidden, as
/// `java.lang.String.getBytes` is, and a member that writes to a collection
/// is shown by the mutable type only.
pub fn shown_java_members(package: &str, class: &str) -> &'static [&'static str] {
    match (package, class) {
        ("kotlin", "CharSequence") => &["chars", "codePoints"],
        ("kotlin", "Throwable") => &[
            "addSuppressed",
            "fillInStackTrace",
            "getLocalizedMessage",
            "getStackTrace",
            "getSuppressed",
            "initCause",
            "printStackTrace",
            "setStackTrace",
        ],
        ("kotlin.collections", "Iterable") => &["forEach", "spliterator"],
        ("kotlin.collections", "Iterator") => &["forEachRemaining"],
        ("kotlin.collections", "Collection") => &["parallelStream", "spliterator", "stream"],
        ("kotlin.collections", "MutableCollection") => &["removeIf"],
        ("kotlin.collections", "MutableList") => &[
            "addFirst",
            "addLast",
            "removeFirst",
            "removeLast",
            "replaceAll",
        ],
        ("kotlin.collections", "Map") => &["forEach", "getOrDefault"],
        ("kotlin.collections", "MutableMap") => &[
            "compute",
            "computeIfAbsent",
            "computeIfPresent",
            "merge",
            "putIfAbsent",
            "remove",
            "replace",
            "replaceAll",
        ],
        _ => &[],
    }
}

/// Whether the JVM signature is eligible for the mapped Kotlin supertype
/// scope, before accounting for members the Kotlin declarations already own.
/// These are the dropped, renamed, special property and mutable signatures
/// from kotlinc's JvmBuiltInsSignatures and SpecialGenericSignatures.
pub fn mapped_java_super_signature(kotlin: &str, java: &str, name: &str, desc: &str) -> bool {
    if matches!(
        (java, name, desc),
        (
            "java.util.Collection" | "java.util.List" | "java.util.Set",
            "toArray",
            "()[Ljava/lang/Object;"
        ) | (
            "java.util.Collection" | "java.util.List" | "java.util.Set",
            "toArray",
            "([Ljava/lang/Object;)[Ljava/lang/Object;"
        ) | (
            "java.lang.annotation.Annotation",
            "annotationType",
            "()Ljava/lang/Class;"
        ) | ("java.lang.Number", "byteValue", "()B")
            | ("java.lang.Number", "shortValue", "()S")
            | ("java.lang.Number", "intValue", "()I")
            | ("java.lang.Number", "longValue", "()J")
            | ("java.lang.Number", "floatValue", "()F")
            | ("java.lang.Number", "doubleValue", "()D")
            | ("java.util.List", "remove", "(I)Ljava/lang/Object;")
            | ("java.lang.CharSequence", "charAt", "(I)C")
            | ("java.lang.CharSequence", "length", "()I")
            | ("java.lang.Enum", "name", "()Ljava/lang/String;")
            | ("java.lang.Enum", "ordinal", "()I")
            | (
                "java.util.Collection" | "java.util.List" | "java.util.Set" | "java.util.Map",
                "size",
                "()I"
            )
            | ("java.util.Map", "keySet", "()Ljava/util/Set;")
            | ("java.util.Map", "values", "()Ljava/util/Collection;")
            | ("java.util.Map", "entrySet", "()Ljava/util/Set;")
    ) {
        return false;
    }
    let mutable_signature = matches!(
        (java, name, desc),
        (
            "java.util.Collection",
            "removeIf",
            "(Ljava/util/function/Predicate;)Z"
        ) | (
            "java.util.List",
            "replaceAll",
            "(Ljava/util/function/UnaryOperator;)V"
        ) | ("java.util.List", "sort", "(Ljava/util/Comparator;)V")
            | (
                "java.util.List",
                "addFirst" | "addLast",
                "(Ljava/lang/Object;)V"
            )
            | (
                "java.util.List",
                "removeFirst" | "removeLast",
                "()Ljava/lang/Object;"
            )
            | (
                "java.util.Map",
                "computeIfAbsent",
                "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;"
            )
            | (
                "java.util.Map",
                "computeIfPresent" | "compute",
                "(Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;"
            )
            | (
                "java.util.Map",
                "merge",
                "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;"
            )
            | (
                "java.util.Map",
                "putIfAbsent" | "replace",
                "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"
            )
            | (
                "java.util.Map",
                "remove",
                "(Ljava/lang/Object;Ljava/lang/Object;)Z"
            )
            | (
                "java.util.Map",
                "replaceAll",
                "(Ljava/util/function/BiFunction;)V"
            )
            | (
                "java.util.Map",
                "replace",
                "(Ljava/lang/Object;Ljava/lang/Object;Ljava/lang/Object;)Z"
            )
    );
    // A non-mutating addition goes on the read-only version, from which
    // the mutable version inherits it.
    mutable_signature == kotlin.starts_with("kotlin.collections.Mutable")
}

/// Whether the Kotlin builtin class `package.class` is a
/// `java.io.Serializable` on the JVM, which its declaration doesn't say.
pub fn is_serializable_builtin(package: &str, class: &str) -> bool {
    package == "kotlin"
        && (matches!(class, "Array" | "Enum" | "Number" | "String" | "Throwable")
            || vlie_type_model::PrimitiveType::from_kotlin_name(
                class.strip_suffix("Array").unwrap_or(class),
            )
            .is_some())
}

/// Whether `a` and `b` are one type under a Kotlin and a JVM name: a mapped
/// type ([`jvm_mapped_name`]), `kotlin.Int` and the wrapper
/// `java.lang.Integer`, or `kotlin.Function1` and the interface
/// `kotlin.jvm.functions.Function1` kotlinc writes for it.
///
/// Two Kotlin names are never one type, whatever JVM type they share: a
/// `java.util.List` is a `List` and a `MutableList`, and a `List` is no
/// `MutableList`.
pub fn same_mapped_type<'db>(
    db: &'db dyn Db,
    platform: vlie_core::TargetPlatform,
    a: TypeId<'db>,
    b: TypeId<'db>,
) -> bool {
    if a == b {
        return true;
    }
    let (a, b) = (dotted(&a.fqn(db)), dotted(&b.fqn(db)));
    // A Kotlin name denotes a JVM one of another name, and two declarations
    // of one name are two classes of different classpath entries.
    a != b && (denotes(&a, platform, &b) || denotes(&b, platform, &a))
}

/// Whether the Kotlin type `kotlin` is the JVM class `jvm`.
fn denotes(kotlin: &str, platform: vlie_core::TargetPlatform, jvm: &str) -> bool {
    let Some(simple) = kotlin.strip_prefix("kotlin.") else {
        return false;
    };
    if jvm_mapped_name(kotlin, platform) == jvm {
        return true;
    }
    platform.uses_jvm()
        && (vlie_type_model::PrimitiveType::from_kotlin_name(simple)
            .is_some_and(|primitive| primitive.boxed_class_name() == jvm)
            || (simple.starts_with("Function")
                && jvm.strip_prefix("kotlin.jvm.functions.") == Some(simple)))
}

/// Whether `id` is the Kotlin class of a JVM mapped-type pair, such as
/// `kotlin.collections.List` or `kotlin.collections.MutableList`, rather than
/// the JVM class both map to (`java.util.List`) or a class with no mapping.
/// See [`jvm_mapped_name`].
pub fn is_kotlin_mapped_type<'db>(
    db: &'db dyn Db,
    platform: vlie_core::TargetPlatform,
    id: TypeId<'db>,
) -> bool {
    let name = dotted(&id.fqn(db));
    jvm_mapped_name(&name, platform) != name
}

fn dotted(fqn: &FqName) -> String {
    if fqn.package.is_empty() {
        fqn.class_path.join(".")
    } else {
        format!("{}.{}", fqn.package, fqn.class_path.join("."))
    }
}

