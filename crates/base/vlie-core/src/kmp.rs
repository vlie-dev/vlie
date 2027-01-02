// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The platforms a compilation targets and what Kotlin imports by default on
//! each.

/// The platform whose libraries and ABI a compilation can use.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "lowercase")
)]
pub enum TargetPlatform {
    /// Metadata shared across targets.
    Common,
    /// Kotlin/JVM or Java.
    #[default]
    Jvm,
    /// Android JVM bytecode.
    Android,
    /// Kotlin/JS.
    Js,
    /// Kotlin/Native.
    Native,
    /// Kotlin/Wasm.
    Wasm,
}

impl TargetPlatform {
    /// Ordered Kotlin default imports for source and library name resolution.
    pub fn kotlin_imports(self) -> &'static [&'static str] {
        const PACKAGES: &[&str] = &[
            "kotlin",
            "kotlin.collections",
            "kotlin.annotation",
            "kotlin.comparisons",
            "kotlin.io",
            "kotlin.ranges",
            "kotlin.sequences",
            "kotlin.text",
            "java.lang",
            "kotlin.jvm",
        ];
        if self.uses_jvm() {
            PACKAGES
        } else {
            &PACKAGES[..PACKAGES.len() - 2]
        }
    }

    /// Whether this target uses JVM platform classes and mapped names.
    pub fn uses_jvm(self) -> bool {
        matches!(self, Self::Jvm | Self::Android)
    }
}

/// How the consuming Kotlin Gradle plugin handles a multiplatform library
/// that some of a shared source set's platform compilations do not resolve.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Serialize, serde::Deserialize),
    serde(rename_all = "kebab-case")
)]
pub enum KmpMetadataVisibility {
    /// Intersect only the platforms that resolve the library.
    ResolvedPlatforms,
    /// The library must resolve on every recorded platform.
    #[default]
    AllPlatforms,
}

/// The default named imports of Kotlin, as `(name, package)` in the order of
/// the names.
///
/// Kotlin imports each built-in classifier of these packages by name, on
/// every target, besides the star imports of
/// [`TargetPlatform::kotlin_imports`]. Such an import ranks above the star
/// imports a file writes, so `List` stays `kotlin.collections.List` under
/// `import java.awt.*`, and brings the package's functions of the name with
/// it.
pub const KOTLIN_DEFAULT_NAMED_IMPORTS: &[(&str, &str)] = &[
    ("Annotation", "kotlin"),
    ("AnnotationRetention", "kotlin.annotation"),
    ("AnnotationTarget", "kotlin.annotation"),
    ("Any", "kotlin"),
    ("Array", "kotlin"),
    ("Boolean", "kotlin"),
    ("BooleanArray", "kotlin"),
    ("BooleanIterator", "kotlin.collections"),
    ("Byte", "kotlin"),
    ("ByteArray", "kotlin"),
    ("ByteIterator", "kotlin.collections"),
    ("Char", "kotlin"),
    ("CharArray", "kotlin"),
    ("CharIterator", "kotlin.collections"),
    ("CharProgression", "kotlin.ranges"),
    ("CharRange", "kotlin.ranges"),
    ("CharSequence", "kotlin"),
    ("Cloneable", "kotlin"),
    ("ClosedRange", "kotlin.ranges"),
    ("Collection", "kotlin.collections"),
    ("Comparable", "kotlin"),
    ("ContextFunctionTypeParams", "kotlin"),
    ("Deprecated", "kotlin"),
    ("DeprecatedSinceKotlin", "kotlin"),
    ("DeprecationLevel", "kotlin"),
    ("Double", "kotlin"),
    ("DoubleArray", "kotlin"),
    ("DoubleIterator", "kotlin.collections"),
    ("DslMarker", "kotlin"),
    ("Enum", "kotlin"),
    ("ExperimentalStdlibApi", "kotlin"),
    ("ExperimentalSubclassOptIn", "kotlin"),
    ("ExtensionFunctionType", "kotlin"),
    ("Float", "kotlin"),
    ("FloatArray", "kotlin"),
    ("FloatIterator", "kotlin.collections"),
    ("Function", "kotlin"),
    ("IgnorableReturnValue", "kotlin"),
    ("Int", "kotlin"),
    ("IntArray", "kotlin"),
    ("IntIterator", "kotlin.collections"),
    ("IntProgression", "kotlin.ranges"),
    ("IntRange", "kotlin.ranges"),
    ("Iterable", "kotlin.collections"),
    ("Iterator", "kotlin.collections"),
    ("List", "kotlin.collections"),
    ("ListIterator", "kotlin.collections"),
    ("Long", "kotlin"),
    ("LongArray", "kotlin"),
    ("LongIterator", "kotlin.collections"),
    ("LongProgression", "kotlin.ranges"),
    ("LongRange", "kotlin.ranges"),
    ("Map", "kotlin.collections"),
    ("MustBeDocumented", "kotlin.annotation"),
    ("MustUseReturnValues", "kotlin"),
    ("MutableCollection", "kotlin.collections"),
    ("MutableIterable", "kotlin.collections"),
    ("MutableIterator", "kotlin.collections"),
    ("MutableList", "kotlin.collections"),
    ("MutableListIterator", "kotlin.collections"),
    ("MutableMap", "kotlin.collections"),
    ("MutableSet", "kotlin.collections"),
    ("Nothing", "kotlin"),
    ("Number", "kotlin"),
    ("OpenEndRange", "kotlin.ranges"),
    ("OptIn", "kotlin"),
    ("ParameterName", "kotlin"),
    ("PublishedApi", "kotlin"),
    ("Repeatable", "kotlin.annotation"),
    ("ReplaceWith", "kotlin"),
    ("RequiresOptIn", "kotlin"),
    ("Retention", "kotlin.annotation"),
    ("Set", "kotlin.collections"),
    ("Short", "kotlin"),
    ("ShortArray", "kotlin"),
    ("ShortIterator", "kotlin.collections"),
    ("SinceKotlin", "kotlin"),
    ("String", "kotlin"),
    ("SubclassOptInRequired", "kotlin"),
    ("Suppress", "kotlin"),
    ("Target", "kotlin.annotation"),
    ("Throwable", "kotlin"),
    ("Unit", "kotlin"),
    ("UnsafeVariance", "kotlin"),
];

/// The package of the default named import of `name`
/// ([`KOTLIN_DEFAULT_NAMED_IMPORTS`]).
pub fn kotlin_default_named_import(name: &str) -> Option<&'static str> {
    KOTLIN_DEFAULT_NAMED_IMPORTS
        .binary_search_by_key(&name, |&(imported, _)| imported)
        .ok()
        .map(|found| KOTLIN_DEFAULT_NAMED_IMPORTS[found].1)
}
