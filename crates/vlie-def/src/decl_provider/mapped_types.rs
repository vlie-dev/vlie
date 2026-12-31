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
pub fn jvm_mapped_name(fqn: &str, platform: vlie_common::TargetPlatform) -> &str {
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
            || vlie_types::PrimitiveType::from_kotlin_name(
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
    platform: vlie_common::TargetPlatform,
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
fn denotes(kotlin: &str, platform: vlie_common::TargetPlatform, jvm: &str) -> bool {
    let Some(simple) = kotlin.strip_prefix("kotlin.") else {
        return false;
    };
    if jvm_mapped_name(kotlin, platform) == jvm {
        return true;
    }
    platform.uses_jvm()
        && (vlie_types::PrimitiveType::from_kotlin_name(simple)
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
    platform: vlie_common::TargetPlatform,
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

/// The Kotlin specification's mapped types: a Kotlin core name and its JVM
/// counterpart denote one type. Both the read-only and the mutable Kotlin
/// name map to the same JVM name, which is what lets a Java `List` satisfy
/// either — Kotlin's own rule for a platform type.
#[cfg(test)]
#[test]
fn kotlin_core_names_map_to_their_jvm_counterparts() {
    assert_eq!(
        jvm_mapped_name("kotlin.Any", vlie_common::TargetPlatform::Common),
        "kotlin.Any"
    );
    assert_eq!(
        jvm_mapped_name("kotlin.collections.List", vlie_common::TargetPlatform::Jvm),
        "java.util.List"
    );
    assert_eq!(
        jvm_mapped_name(
            "kotlin.collections.MutableList",
            vlie_common::TargetPlatform::Jvm
        ),
        "java.util.List"
    );
    assert_eq!(
        jvm_mapped_name("kotlin.Any", vlie_common::TargetPlatform::Jvm),
        "java.lang.Object"
    );
    assert_eq!(
        jvm_mapped_name("kotlin.String", vlie_common::TargetPlatform::Jvm),
        "java.lang.String"
    );
    assert_eq!(
        jvm_mapped_name(
            "kotlin.collections.Iterable",
            vlie_common::TargetPlatform::Jvm
        ),
        "java.lang.Iterable"
    );
    // An unmapped name is returned unchanged — the table must never
    // silently equate two unrelated types.
    assert_eq!(
        jvm_mapped_name("com.example.List", vlie_common::TargetPlatform::Jvm),
        "com.example.List"
    );
    assert_eq!(
        jvm_mapped_name("java.util.List", vlie_common::TargetPlatform::Jvm),
        "java.util.List"
    );
}

/// A row of the mapped-type table, checked in both directions: the Kotlin
/// name maps to the JVM name on JVM and Android, stays unchanged elsewhere,
/// and the JVM name maps back to the read-only Kotlin name. Each row is its
/// own test so a failure names the row.
macro_rules! mapped_row {
    ($test:ident, $kotlin:literal, $jvm:literal $(, mutable $mutable:literal)?) => {
        #[cfg(test)]
        #[test]
        fn $test() {
            use vlie_common::TargetPlatform;
            use vlie_stubs::kotlin_mapped_name;
            assert_eq!(jvm_mapped_name($kotlin, TargetPlatform::Jvm), $jvm);
            assert_eq!(jvm_mapped_name($kotlin, TargetPlatform::Common), $kotlin);
            assert_eq!(kotlin_mapped_name($jvm), Some($kotlin));
            $(
                assert_eq!(jvm_mapped_name($mutable, TargetPlatform::Jvm), $jvm);
                assert_eq!(jvm_mapped_name($mutable, TargetPlatform::Common), $mutable);
                assert_ne!(kotlin_mapped_name($jvm), Some($mutable));
            )?
        }
    };
}

mapped_row!(row_any, "kotlin.Any", "java.lang.Object");
mapped_row!(row_string, "kotlin.String", "java.lang.String");
mapped_row!(
    row_char_sequence,
    "kotlin.CharSequence",
    "java.lang.CharSequence"
);
mapped_row!(row_comparable, "kotlin.Comparable", "java.lang.Comparable");
mapped_row!(row_number, "kotlin.Number", "java.lang.Number");
mapped_row!(row_throwable, "kotlin.Throwable", "java.lang.Throwable");
mapped_row!(row_cloneable, "kotlin.Cloneable", "java.lang.Cloneable");
mapped_row!(
    row_annotation,
    "kotlin.Annotation",
    "java.lang.annotation.Annotation"
);
mapped_row!(
    row_iterable,
    "kotlin.collections.Iterable",
    "java.lang.Iterable",
    mutable "kotlin.collections.MutableIterable"
);
mapped_row!(
    row_collection,
    "kotlin.collections.Collection",
    "java.util.Collection",
    mutable "kotlin.collections.MutableCollection"
);
mapped_row!(
    row_list,
    "kotlin.collections.List",
    "java.util.List",
    mutable "kotlin.collections.MutableList"
);
mapped_row!(
    row_set,
    "kotlin.collections.Set",
    "java.util.Set",
    mutable "kotlin.collections.MutableSet"
);
mapped_row!(
    row_map,
    "kotlin.collections.Map",
    "java.util.Map",
    mutable "kotlin.collections.MutableMap"
);
mapped_row!(
    row_map_entry,
    "kotlin.collections.Map.Entry",
    "java.util.Map.Entry",
    mutable "kotlin.collections.MutableMap.MutableEntry"
);
mapped_row!(
    row_iterator,
    "kotlin.collections.Iterator",
    "java.util.Iterator",
    mutable "kotlin.collections.MutableIterator"
);
mapped_row!(
    row_list_iterator,
    "kotlin.collections.ListIterator",
    "java.util.ListIterator",
    mutable "kotlin.collections.MutableListIterator"
);

/// An extension on a boxed primitive is found by its Kotlin type, for
/// every primitive the type model has.
#[cfg(test)]
#[test]
fn a_wrapper_class_has_the_receiver_key_of_its_primitive() {
    for primitive in vlie_types::PrimitiveType::ALL {
        assert_eq!(
            vlie_stubs::receiver_key(primitive.boxed_class_name()),
            format!("kotlin.{}", primitive.kotlin_name())
        );
    }
}

#[cfg(test)]
#[test]
fn unmapped_jvm_name_has_no_kotlin_name() {
    use vlie_stubs::kotlin_mapped_name;
    assert_eq!(kotlin_mapped_name("com.example.List"), None);
    assert_eq!(kotlin_mapped_name("java.util.ArrayList"), None);
}

/// Kotlin member lookup on a compiled Kotlin class resolves metadata
/// names and excludes JVM-only property accessors/backing fields
/// (`PropertyPart`), `$default` bridges (`DefaultBridge`), and JVM-only
/// names of renamed functions (`@JvmName`, value-class mangling), while
/// Java lookup still sees the class file's JVM members.
#[cfg(test)]
#[test]
fn kotlin_member_lookup_hides_jvm_property_parts_bridges_and_renamed_names() {
    use std::sync::Arc;

    use smol_str::SmolStr;
    use vlie_common::Language;
    use vlie_salsa::DeclOrigin;
    use vlie_stubs::kotlin_model::{
        JvmPropertySignature, KotlinFunction, KotlinMemberInfo, KotlinMemberKind, KotlinModality,
        KotlinModifiers, KotlinProperty, KotlinPropertyRole, KotlinType, KotlinVisibility,
    };
    use vlie_stubs::{ClassStub, MemberKind, MemberStub};

    use crate::item_tree::Name;

    use super::TypeDecl;

    let make_fn = |name: &str| KotlinFunction {
        name: SmolStr::new(name),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers(0),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters: Vec::new(),
        return_type: KotlinType::class("kotlin.Unit"),
        contract: None,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    };
    let make_prop = |name: &str, is_var: bool| KotlinProperty {
        name: SmolStr::new(name),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers(0).with(KotlinModifiers::VAR, is_var),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        return_type: KotlinType::class("kotlin.String"),
        getter: None,
        setter: None,
        setter_parameter: None,
        getter_contract: None,
        jvm: JvmPropertySignature::default(),
        annotations: Vec::new(),
        hidden_api_since: None,
    };
    let method_kind = MemberKind::Method {
        is_static: false,
        is_default: false,
        is_vararg: false,
    };

    let mut stub = ClassStub::new("pkg.Sample".into());
    stub.members = vec![
        // 0: getter of `val simpleName`
        MemberStub {
            name: "getSimpleName".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                property: "simpleName".into(),
                role: KotlinPropertyRole::Getter,
            }),
            ..MemberStub::default()
        },
        // 1: backing field of `val simpleName`
        MemberStub {
            name: "simpleName".into(),
            kind: MemberKind::Field {
                is_static: false,
                is_volatile: false,
            },
            kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                property: "simpleName".into(),
                role: KotlinPropertyRole::BackingField,
            }),
            ..MemberStub::default()
        },
        // 2: `val simpleName` property
        MemberStub {
            name: "simpleName".into(),
            kind: MemberKind::Property {
                is_static: false,
                is_var: false,
                is_const: false,
                is_lateinit: false,
                getter: Some("getSimpleName".into()),
                setter: None,
                backing_field: Some("simpleName".into()),
            },
            kotlin_info: Some(KotlinMemberInfo::Property(Box::new(make_prop(
                "simpleName",
                false,
            )))),
            ..MemberStub::default()
        },
        // 3: getter of `var isOpen` (same JVM name as property)
        MemberStub {
            name: "isOpen".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                property: "isOpen".into(),
                role: KotlinPropertyRole::Getter,
            }),
            ..MemberStub::default()
        },
        // 4: setter of `var isOpen`
        MemberStub {
            name: "setOpen".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                property: "isOpen".into(),
                role: KotlinPropertyRole::Setter,
            }),
            ..MemberStub::default()
        },
        // 5: `var isOpen` property
        MemberStub {
            name: "isOpen".into(),
            kind: MemberKind::Property {
                is_static: false,
                is_var: true,
                is_const: false,
                is_lateinit: false,
                getter: Some("isOpen".into()),
                setter: Some("setOpen".into()),
                backing_field: None,
            },
            kotlin_info: Some(KotlinMemberInfo::Property(Box::new(make_prop(
                "isOpen", true,
            )))),
            ..MemberStub::default()
        },
        // 6: getter of `val first`
        MemberStub {
            name: "getFirst".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                property: "first".into(),
                role: KotlinPropertyRole::Getter,
            }),
            ..MemberStub::default()
        },
        // 7: explicit Kotlin method also named `getFirst`
        MemberStub {
            name: "getFirst".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::Function(Box::new(make_fn("getFirst")))),
            ..MemberStub::default()
        },
        // 8: `$default` bridge
        MemberStub {
            name: "greet$default".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::DefaultBridge { of: "greet".into() }),
            ..MemberStub::default()
        },
        // 9: `@JvmName("jvmOnly") fun ktOnly()`
        MemberStub {
            name: "jvmOnly".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::Function(Box::new(make_fn("ktOnly")))),
            ..MemberStub::default()
        },
        // 10: value-class mangled `fun plus()`
        MemberStub {
            name: "plus-LRDsOJo".into(),
            kind: method_kind,
            kotlin_info: Some(KotlinMemberInfo::Function(Box::new(make_fn("plus")))),
            ..MemberStub::default()
        },
    ];

    let decl = TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        vlie_stubs::ClassLocation {
            jar_index: 0,
            class_path: "pkg/Sample.class".into(),
        },
    );
    let db = vlie_salsa::TestDb::new();
    let indices = |lang: Language, name: &str| -> Vec<u32> {
        decl.members_named_in(db.db(), lang, &Name::new(name))
            .iter()
            .map(|m| m.member_index)
            .collect()
    };

    // Kotlin hides property getters, setters, backing fields, `$default`
    // bridges, and JVM-only names of renamed functions.
    assert_eq!(
        indices(Language::Kotlin, "getSimpleName"),
        Vec::<u32>::new()
    );
    assert_eq!(indices(Language::Kotlin, "simpleName"), vec![2]);
    assert_eq!(indices(Language::Kotlin, "isOpen"), vec![5]);
    assert_eq!(indices(Language::Kotlin, "setOpen"), Vec::<u32>::new());
    assert_eq!(indices(Language::Kotlin, "getFirst"), vec![7]);
    assert_eq!(
        indices(Language::Kotlin, "greet$default"),
        Vec::<u32>::new()
    );
    assert_eq!(indices(Language::Kotlin, "jvmOnly"), Vec::<u32>::new());
    assert_eq!(indices(Language::Kotlin, "ktOnly"), vec![9]);
    assert_eq!(indices(Language::Kotlin, "plus-LRDsOJo"), Vec::<u32>::new());
    assert_eq!(indices(Language::Kotlin, "plus"), vec![10]);

    // Java still sees the class file's JVM members.
    assert_eq!(indices(Language::Java, "getSimpleName"), vec![0]);
    assert_eq!(indices(Language::Java, "simpleName"), vec![1, 2]);
    assert_eq!(indices(Language::Java, "isOpen"), vec![3, 5]);
    assert_eq!(indices(Language::Java, "setOpen"), vec![4]);
    assert_eq!(indices(Language::Java, "getFirst"), vec![6, 7]);
    assert_eq!(indices(Language::Java, "greet$default"), vec![8]);
    assert_eq!(indices(Language::Java, "jvmOnly"), vec![9]);
    assert_eq!(indices(Language::Java, "ktOnly"), Vec::<u32>::new());
    assert_eq!(indices(Language::Java, "plus-LRDsOJo"), vec![10]);
    assert_eq!(indices(Language::Java, "plus"), Vec::<u32>::new());
}

/// Legacy interface defaults produce a JVM instance method in each implementing
/// Kotlin class, but only the interface declares that method in Kotlin metadata.
#[cfg(test)]
#[test]
fn kotlin_member_lookup_hides_legacy_interface_forwarders() {
    use std::sync::Arc;

    use vlie_common::Language;
    use vlie_salsa::DeclOrigin;
    use vlie_stubs::{ClassStub, KotlinClassInfo, MemberKind, MemberStub};

    use crate::item_tree::Name;

    use super::TypeDecl;

    let db = vlie_salsa::TestDb::new();
    for (info, hides_forwarder) in [
        (Some(KotlinClassInfo::default()), true),
        (
            Some(KotlinClassInfo {
                metadata_undecoded: true,
                ..KotlinClassInfo::default()
            }),
            false,
        ),
        (None, false),
    ] {
        let mut stub = ClassStub::new("pkg.Build".into());
        stub.kotlin_info = info;
        stub.ambiguous_kotlin_function_members = vec![2, 3];
        stub.members = vec![
            MemberStub {
                name: "plugins".into(),
                kind: MemberKind::Method {
                    is_static: false,
                    is_default: false,
                    is_vararg: false,
                },
                ..MemberStub::default()
            },
            MemberStub {
                name: "values".into(),
                kind: MemberKind::Method {
                    is_static: true,
                    is_default: false,
                    is_vararg: false,
                },
                ..MemberStub::default()
            },
            MemberStub {
                name: "ambiguous".into(),
                kind: MemberKind::Method {
                    is_static: false,
                    is_default: false,
                    is_vararg: false,
                },
                ..MemberStub::default()
            },
            MemberStub {
                name: "ambiguous".into(),
                kind: MemberKind::Method {
                    is_static: false,
                    is_default: false,
                    is_vararg: false,
                },
                ..MemberStub::default()
            },
        ];
        let decl = TypeDecl::bytecode(
            Arc::new(stub),
            DeclOrigin::Bytecode,
            vlie_stubs::ClassLocation {
                jar_index: 0,
                class_path: "pkg/Build.class".into(),
            },
        );
        assert_eq!(
            decl.members_named_in(db.db(), Language::Kotlin, &Name::new("plugins"))
                .is_empty(),
            hides_forwarder,
        );
        assert!(
            !decl
                .members_named_in(db.db(), Language::Java, &Name::new("plugins"))
                .is_empty()
        );
        assert!(
            !decl
                .members_named_in(db.db(), Language::Kotlin, &Name::new("values"))
                .is_empty()
        );
        assert_eq!(
            decl.members_named_in(db.db(), Language::Kotlin, &Name::new("ambiguous"))
                .iter()
                .count(),
            2
        );
        assert_eq!(
            decl.members_named_in(db.db(), Language::Java, &Name::new("ambiguous"))
                .iter()
                .count(),
            2
        );
    }
}

/// The facade package member query retains structural methods that an
/// ambiguous metadata reconciliation left unmatched, but no forwarder.
#[cfg(test)]
#[test]
fn ambiguous_kotlin_facade_package_names_keep_recovery_candidates() {
    use std::sync::Arc;

    use vlie_salsa::DeclOrigin;
    use vlie_stubs::{ClassStub, KotlinClassInfo, MemberKind, MemberStub};

    use super::TypeDecl;

    let mut stub = ClassStub::new("p.FKt".into());
    stub.kotlin_info = Some(KotlinClassInfo {
        is_file_facade: true,
        ..KotlinClassInfo::default()
    });
    stub.members = ["call", "call", "forwarder"]
        .into_iter()
        .map(|name| MemberStub {
            name: name.into(),
            kind: MemberKind::Method {
                is_static: true,
                is_default: false,
                is_vararg: false,
            },
            ..MemberStub::default()
        })
        .collect();
    stub.ambiguous_kotlin_function_members = vec![0, 1];
    let decl = TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        vlie_stubs::ClassLocation {
            jar_index: 0,
            class_path: "p/FKt.class".into(),
        },
    );
    let db = vlie_salsa::TestDb::new();
    let members = decl.members(db.db());
    assert_eq!(decl.kotlin_package_member_name(&members[0]), Some("call"));
    assert_eq!(decl.kotlin_package_member_name(&members[1]), Some("call"));
    assert_eq!(decl.kotlin_package_member_name(&members[2]), None);
}

/// Real compiled JARs (`kotlin-fixtures.jar` and `java-fixtures.jar`) go
/// through full `@kotlin.Metadata` reconciliation: Kotlin lookup hides
/// `PropertyPart` getters (`DataPoint.getX`, `KotlinAnimal.getName`) and
/// `DefaultBridge` (`DataPoint.copy$default`) while exposing properties
/// (`x`, `name`) and Java binary getters (`Animal.getName`); Java lookup
/// continues to see the JVM members.
#[cfg(test)]
#[test]
fn binary_jar_kotlin_vs_java_member_lookup() {
    use std::sync::Arc;

    use vlie_common::Language;
    use vlie_salsa::DeclOrigin;

    use crate::item_tree::Name;

    use super::{MemberDeclKind, TypeDecl};

    let fixtures =
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../vlie-stubs/tests/fixtures");
    let load = |jar_name: &str, class_path: &str| {
        let bytes = vlie_stubs::JarReader::from_path(&fixtures.join(jar_name))
            .unwrap()
            .read_class_bytes(class_path)
            .unwrap();
        let stub = Arc::new(vlie_stubs::parse_class_from_bytes(&bytes).unwrap());
        TypeDecl::bytecode(
            stub,
            DeclOrigin::Bytecode,
            vlie_stubs::ClassLocation {
                jar_index: 0,
                class_path: class_path.into(),
            },
        )
    };

    let db = vlie_salsa::TestDb::new();
    let data_point = load("kotlin-fixtures.jar", "com/example/DataPoint.class");
    let kt_animal = load("kotlin-fixtures.jar", "com/example/KotlinAnimal.class");
    let java_animal = load("java-fixtures.jar", "com/example/Animal.class");

    // Kotlin hides property getters and `$default` bridges on DataPoint.
    assert!(
        data_point
            .members_named_in(db.db(), Language::Kotlin, &Name::new("getX"))
            .is_empty()
    );
    assert!(
        data_point
            .members_named_in(db.db(), Language::Kotlin, &Name::new("getLabel"))
            .is_empty()
    );
    assert!(
        data_point
            .members_named_in(db.db(), Language::Kotlin, &Name::new("copy$default"))
            .is_empty()
    );
    assert!(
        data_point
            .members_named_in(db.db(), Language::Kotlin, &Name::new("x"))
            .iter()
            .all(|m| matches!(m.kind, MemberDeclKind::Property { .. }))
    );
    assert!(
        !data_point
            .members_named_in(db.db(), Language::Kotlin, &Name::new("x"))
            .is_empty()
    );
    assert!(
        data_point
            .members_named_in(db.db(), Language::Kotlin, &Name::new("copy"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
    );

    // Java still sees the JVM getters on DataPoint.
    assert!(
        data_point
            .members_named_in(db.db(), Language::Java, &Name::new("getX"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
    );
    assert!(
        data_point
            .members_named_in(db.db(), Language::Java, &Name::new("getLabel"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
    );

    // Kotlin hides `KotlinAnimal.getName`, but keeps Java `Animal.getName`.
    assert!(
        kt_animal
            .members_named_in(db.db(), Language::Kotlin, &Name::new("getName"))
            .is_empty()
    );
    assert!(
        kt_animal
            .members_named_in(db.db(), Language::Kotlin, &Name::new("name"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Property { .. }))
    );
    assert!(
        kt_animal
            .members_named_in(db.db(), Language::Java, &Name::new("getName"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
    );
    assert!(
        java_animal
            .members_named_in(db.db(), Language::Kotlin, &Name::new("getName"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
    );
    assert!(
        java_animal
            .members_named_in(db.db(), Language::Java, &Name::new("getName"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
    );
}
