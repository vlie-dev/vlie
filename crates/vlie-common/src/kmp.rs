// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin Multiplatform source-set classification by directory convention.
//!
//! When the build supplies no source-set graph, KMP lays its sources
//! out by a strict Gradle convention: every file lives under
//! `src/<sourceSet>/<lang>/…`, where `<sourceSet>` names a compilation
//! (`commonMain`, `jvmMain`, `iosTest`, `linuxX64Main`, …). This module reads
//! that convention off a file's logical path so the multiplatform layer can tell
//! *common* code (where `expect` declarations live) from *platform* code (where
//! `actual` declarations live) without a resolved build graph.
//!
//! The classification is purely lexical — it never guarantees the project is
//! actually KMP — so consumers gate on corroborating signals (an `expect`/
//! `actual` modifier, a KMP Gradle plugin) before treating a path as
//! multiplatform.

use smol_str::SmolStr;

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

/// Whether a source set holds common code (compiled for every target) or
/// platform-specific code (compiled for one target family).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceSetKind {
    /// `commonMain` / `commonTest` — hosts `expect` declarations.
    Common,
    /// A platform source set (`jvmMain`, `iosTest`, `linuxX64Main`, …) — hosts
    /// `actual` declarations.
    Platform,
}

/// Whether a source set is a production (`…Main`) or test (`…Test`) compilation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Compilation {
    Main,
    Test,
}

/// A Kotlin Multiplatform source set read off a file's logical path.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceSet {
    /// The source-set directory name verbatim (e.g. `commonMain`, `jvmTest`).
    pub name: SmolStr,
    pub kind: SourceSetKind,
    /// `Main`/`Test` when the name carries the conventional suffix; `None` for a
    /// custom source set that follows neither (e.g. `desktopIntegration`).
    pub compilation: Option<Compilation>,
}

/// Classify the KMP source set a logical path belongs to, or `None` when the
/// path does not follow the `…/src/<sourceSet>/…` convention.
///
/// The source-set name is the path segment immediately following the last `src`
/// segment; `commonMain`/`commonTest` (and any `common`-prefixed set) classify as
/// [`SourceSetKind::Common`], everything else as [`SourceSetKind::Platform`]. The
/// trailing `Main`/`Test` fixes the [`Compilation`]. The path is taken verbatim —
/// callers pass a [`crate::logical_path`] result.
pub fn classify_source_set(logical_path: &str) -> Option<SourceSet> {
    let name = source_set_segment(logical_path)?;
    if name.is_empty() {
        return None;
    }
    let kind = if name.starts_with("common") {
        SourceSetKind::Common
    } else {
        SourceSetKind::Platform
    };
    let compilation = if name.ends_with("Main") || name == "main" {
        Some(Compilation::Main)
    } else if name.ends_with("Test") || name == "test" {
        Some(Compilation::Test)
    } else {
        None
    };
    Some(SourceSet {
        name: SmolStr::new(name),
        kind,
        compilation,
    })
}

/// Whether a logical path belongs to a KMP *common* source set — where `expect`
/// declarations are legal.
pub fn is_common_source(logical_path: &str) -> bool {
    classify_source_set(logical_path).is_some_and(|s| s.kind == SourceSetKind::Common)
}

/// The directory segment immediately after the last `src` component, or `None`.
///
/// The candidate must be a *directory* — i.e. followed by at least one more
/// segment (the language dir and the file) — so a flat `src/File.kt` (where the
/// segment after `src` is the file itself) is not mistaken for a source set.
fn source_set_segment(logical_path: &str) -> Option<&str> {
    let segments: Vec<&str> = logical_path.split('/').collect();
    let mut found: Option<&str> = None;
    for i in 0..segments.len() {
        // `segments[i+1]` is the source-set candidate; it must itself be a
        // directory, so there must be a further `segments[i+2]`.
        if segments[i] == "src" && i + 2 < segments.len() {
            found = Some(segments[i + 1]);
        }
    }
    found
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_main_is_common() {
        let s = classify_source_set("/p/src/commonMain/kotlin/Foo.kt").unwrap();
        assert_eq!(s.name, "commonMain");
        assert_eq!(s.kind, SourceSetKind::Common);
        assert_eq!(s.compilation, Some(Compilation::Main));
    }

    #[test]
    fn common_test_is_common() {
        let s = classify_source_set("/p/src/commonTest/kotlin/FooTest.kt").unwrap();
        assert_eq!(s.kind, SourceSetKind::Common);
        assert_eq!(s.compilation, Some(Compilation::Test));
    }

    #[test]
    fn platform_source_sets() {
        for (path, name) in [
            ("/p/src/jvmMain/kotlin/A.kt", "jvmMain"),
            ("/p/src/iosTest/kotlin/A.kt", "iosTest"),
            ("/p/src/linuxX64Main/kotlin/A.kt", "linuxX64Main"),
            ("/p/src/androidMain/kotlin/A.kt", "androidMain"),
            ("/p/src/jsMain/kotlin/A.kt", "jsMain"),
        ] {
            let s = classify_source_set(path).unwrap();
            assert_eq!(s.name, name);
            assert_eq!(s.kind, SourceSetKind::Platform, "{path}");
        }
    }

    #[test]
    fn compilation_suffix() {
        assert_eq!(
            classify_source_set("/p/src/jvmMain/kotlin/A.kt")
                .unwrap()
                .compilation,
            Some(Compilation::Main)
        );
        assert_eq!(
            classify_source_set("/p/src/jvmTest/kotlin/A.kt")
                .unwrap()
                .compilation,
            Some(Compilation::Test)
        );
    }

    #[test]
    fn custom_source_set_without_suffix() {
        let s = classify_source_set("/p/src/desktopIntegration/kotlin/A.kt").unwrap();
        assert_eq!(s.kind, SourceSetKind::Platform);
        assert_eq!(s.compilation, None);
    }

    #[test]
    fn nested_src_takes_innermost() {
        // A module's own `src` wins over an ancestor `src`.
        let s = classify_source_set("/repo/src/app/src/jvmMain/kotlin/A.kt").unwrap();
        assert_eq!(s.name, "jvmMain");
    }

    #[test]
    fn no_src_component() {
        assert!(classify_source_set("/p/commonMain/kotlin/A.kt").is_none());
        assert!(classify_source_set("Foo.kt").is_none());
    }

    #[test]
    fn file_directly_under_src_is_not_a_source_set() {
        // A flat `src/File.kt` — the segment after `src` is the file, not a
        // source-set directory, so there is no source set to classify.
        assert!(classify_source_set("/p/src/File.kt").is_none());
        assert!(classify_source_set("src/File0.kt").is_none());
    }

    #[test]
    fn is_common_source_helper() {
        assert!(is_common_source("/p/src/commonMain/kotlin/A.kt"));
        assert!(!is_common_source("/p/src/jvmMain/kotlin/A.kt"));
        assert!(!is_common_source("/p/no/here.kt"));
    }
}
