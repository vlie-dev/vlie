// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JDK and Kotlin standard library types and annotations the analysis
//! names by identity (ADR-0862 step 6). One table spells each name once, so a
//! check asks `fqn.is(WellKnownType::JavaLangObject)` and never compares
//! package and class strings of its own.

use crate::{Db, FqName, TypeId};

macro_rules! well_known {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$vmeta:meta])* $variant:ident = ($package:literal, [$($segment:literal),+]), )+
        }
    ) => {
        $(#[$meta])*
        #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
        $vis enum $name {
            $( $(#[$vmeta])* $variant, )+
        }

        impl $name {
            /// Every variant, in declaration order.
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// The package the type is declared in.
            pub fn package(self) -> &'static str {
                match self {
                    $( $name::$variant => $package, )+
                }
            }

            /// The type's class path inside its package, outermost first.
            pub fn class_path(self) -> &'static [&'static str] {
                match self {
                    $( $name::$variant => &[$($segment),+], )+
                }
            }

            /// The type's qualified source name, as `java.util.Map.Entry`.
            pub fn qualified_name(self) -> &'static str {
                match self {
                    $( $name::$variant => concat!($package, $(".", $segment),+), )+
                }
            }

            /// The type's simple name, the last segment of its class path.
            pub fn simple_name(self) -> &'static str {
                let path = self.class_path();
                path[path.len() - 1]
            }

            /// The variant `fqn` names, or `None` when it names none: one
            /// hash lookup in a table built on first use.
            pub fn of(fqn: &FqName) -> Option<Self> {
                static BY_NAME: std::sync::OnceLock<rustc_hash::FxHashMap<FqName, $name>> =
                    std::sync::OnceLock::new();
                BY_NAME
                    .get_or_init(|| {
                        Self::ALL
                            .iter()
                            .map(|&w| (FqName::from_segments(w.package(), w.class_path()), w))
                            .collect()
                    })
                    .get(fqn)
                    .copied()
            }
        }
    };
}

well_known! {
    /// A type of the JDK or the Kotlin standard library that a rule of
    /// either language names.
    pub enum WellKnownType {
        /// `java.lang.Object`, the Java top type.
        JavaLangObject = ("java.lang", ["Object"]),
        /// `java.lang.String`.
        JavaLangString = ("java.lang", ["String"]),
        /// `java.lang.Class`.
        JavaLangClass = ("java.lang", ["Class"]),
        /// `java.lang.CharSequence`.
        JavaLangCharSequence = ("java.lang", ["CharSequence"]),
        /// `java.lang.Throwable`, the root of every exception.
        JavaLangThrowable = ("java.lang", ["Throwable"]),
        /// `java.lang.Iterable`, the enhanced `for` statement's source.
        JavaLangIterable = ("java.lang", ["Iterable"]),
        /// `java.lang.Comparable`.
        JavaLangComparable = ("java.lang", ["Comparable"]),
        /// `java.lang.Cloneable`.
        JavaLangCloneable = ("java.lang", ["Cloneable"]),
        /// `java.lang.Number`.
        JavaLangNumber = ("java.lang", ["Number"]),
        /// `java.lang.Enum`, every enum's superclass.
        JavaLangEnum = ("java.lang", ["Enum"]),
        /// `java.lang.Record`, every record's superclass.
        JavaLangRecord = ("java.lang", ["Record"]),
        /// `java.lang.Boolean`.
        JavaLangBoolean = ("java.lang", ["Boolean"]),
        /// `java.lang.Byte`.
        JavaLangByte = ("java.lang", ["Byte"]),
        /// `java.lang.Short`.
        JavaLangShort = ("java.lang", ["Short"]),
        /// `java.lang.Character`.
        JavaLangCharacter = ("java.lang", ["Character"]),
        /// `java.lang.Integer`.
        JavaLangInteger = ("java.lang", ["Integer"]),
        /// `java.lang.Long`.
        JavaLangLong = ("java.lang", ["Long"]),
        /// `java.lang.Float`.
        JavaLangFloat = ("java.lang", ["Float"]),
        /// `java.lang.Double`.
        JavaLangDouble = ("java.lang", ["Double"]),
        /// `java.lang.Void`.
        JavaLangVoid = ("java.lang", ["Void"]),
        /// `java.lang.annotation.Annotation`, every annotation interface's
        /// superinterface.
        JavaLangAnnotation = ("java.lang.annotation", ["Annotation"]),
        /// `java.io.Serializable`.
        JavaIoSerializable = ("java.io", ["Serializable"]),
        /// `java.util.Iterator`.
        JavaUtilIterator = ("java.util", ["Iterator"]),
        /// `java.util.ListIterator`.
        JavaUtilListIterator = ("java.util", ["ListIterator"]),
        /// `java.util.Collection`.
        JavaUtilCollection = ("java.util", ["Collection"]),
        /// `java.util.List`.
        JavaUtilList = ("java.util", ["List"]),
        /// `java.util.Set`.
        JavaUtilSet = ("java.util", ["Set"]),
        /// `java.util.Map`.
        JavaUtilMap = ("java.util", ["Map"]),
        /// `java.util.Map.Entry`.
        JavaUtilMapEntry = ("java.util", ["Map", "Entry"]),
        /// `java.util.Optional`.
        JavaUtilOptional = ("java.util", ["Optional"]),
        /// `java.util.Comparator`.
        JavaUtilComparator = ("java.util", ["Comparator"]),
        /// `kotlin.Any`, the Kotlin top type.
        KotlinAny = ("kotlin", ["Any"]),
        /// `kotlin.Nothing`, the Kotlin bottom type.
        KotlinNothing = ("kotlin", ["Nothing"]),
        /// `kotlin.Unit`.
        KotlinUnit = ("kotlin", ["Unit"]),
        /// `kotlin.UByte`.
        KotlinUByte = ("kotlin", ["UByte"]),
        /// `kotlin.UShort`.
        KotlinUShort = ("kotlin", ["UShort"]),
        /// `kotlin.UInt`.
        KotlinUInt = ("kotlin", ["UInt"]),
        /// `kotlin.ULong`.
        KotlinULong = ("kotlin", ["ULong"]),
        /// `kotlin.String`.
        KotlinString = ("kotlin", ["String"]),
        /// `kotlin.CharSequence`.
        KotlinCharSequence = ("kotlin", ["CharSequence"]),
        /// `kotlin.Number`.
        KotlinNumber = ("kotlin", ["Number"]),
        /// `kotlin.Comparable`.
        KotlinComparable = ("kotlin", ["Comparable"]),
        /// `kotlin.Throwable`.
        KotlinThrowable = ("kotlin", ["Throwable"]),
        /// `kotlin.Annotation`.
        KotlinAnnotation = ("kotlin", ["Annotation"]),
        /// `kotlin.Cloneable`.
        KotlinCloneable = ("kotlin", ["Cloneable"]),
        /// `kotlin.Array`.
        KotlinArray = ("kotlin", ["Array"]),
        /// `kotlin.Boolean`.
        KotlinBoolean = ("kotlin", ["Boolean"]),
        /// `kotlin.Byte`.
        KotlinByte = ("kotlin", ["Byte"]),
        /// `kotlin.Short`.
        KotlinShort = ("kotlin", ["Short"]),
        /// `kotlin.Char`.
        KotlinChar = ("kotlin", ["Char"]),
        /// `kotlin.Int`.
        KotlinInt = ("kotlin", ["Int"]),
        /// `kotlin.Long`.
        KotlinLong = ("kotlin", ["Long"]),
        /// `kotlin.Float`.
        KotlinFloat = ("kotlin", ["Float"]),
        /// `kotlin.Double`.
        KotlinDouble = ("kotlin", ["Double"]),
        /// `kotlin.BooleanArray`.
        KotlinBooleanArray = ("kotlin", ["BooleanArray"]),
        /// `kotlin.ByteArray`.
        KotlinByteArray = ("kotlin", ["ByteArray"]),
        /// `kotlin.ShortArray`.
        KotlinShortArray = ("kotlin", ["ShortArray"]),
        /// `kotlin.CharArray`.
        KotlinCharArray = ("kotlin", ["CharArray"]),
        /// `kotlin.IntArray`.
        KotlinIntArray = ("kotlin", ["IntArray"]),
        /// `kotlin.LongArray`.
        KotlinLongArray = ("kotlin", ["LongArray"]),
        /// `kotlin.FloatArray`.
        KotlinFloatArray = ("kotlin", ["FloatArray"]),
        /// `kotlin.DoubleArray`.
        KotlinDoubleArray = ("kotlin", ["DoubleArray"]),
        /// `kotlin.reflect.KClass`.
        KotlinKClass = ("kotlin.reflect", ["KClass"]),
        /// `kotlin.collections.Iterable`.
        KotlinIterable = ("kotlin.collections", ["Iterable"]),
        /// `kotlin.collections.MutableIterable`.
        KotlinMutableIterable = ("kotlin.collections", ["MutableIterable"]),
        /// `kotlin.collections.Iterator`.
        KotlinIterator = ("kotlin.collections", ["Iterator"]),
        /// `kotlin.collections.MutableIterator`.
        KotlinMutableIterator = ("kotlin.collections", ["MutableIterator"]),
        /// `kotlin.collections.ListIterator`.
        KotlinListIterator = ("kotlin.collections", ["ListIterator"]),
        /// `kotlin.collections.MutableListIterator`.
        KotlinMutableListIterator = ("kotlin.collections", ["MutableListIterator"]),
        /// `kotlin.collections.Collection`.
        KotlinCollection = ("kotlin.collections", ["Collection"]),
        /// `kotlin.collections.MutableCollection`.
        KotlinMutableCollection = ("kotlin.collections", ["MutableCollection"]),
        /// `kotlin.collections.List`.
        KotlinList = ("kotlin.collections", ["List"]),
        /// `kotlin.collections.MutableList`.
        KotlinMutableList = ("kotlin.collections", ["MutableList"]),
        /// `kotlin.collections.Set`.
        KotlinSet = ("kotlin.collections", ["Set"]),
        /// `kotlin.collections.MutableSet`.
        KotlinMutableSet = ("kotlin.collections", ["MutableSet"]),
        /// `kotlin.collections.Map`.
        KotlinMap = ("kotlin.collections", ["Map"]),
        /// `kotlin.collections.MutableMap`.
        KotlinMutableMap = ("kotlin.collections", ["MutableMap"]),
        /// `kotlin.collections.Map.Entry`.
        KotlinMapEntry = ("kotlin.collections", ["Map", "Entry"]),
        /// `kotlin.collections.MutableMap.MutableEntry`.
        KotlinMutableMapEntry = ("kotlin.collections", ["MutableMap", "MutableEntry"]),
    }
}

well_known! {
    /// An annotation of the JDK, the Kotlin standard library or the Android
    /// SDK whose presence a rule of either language reads.
    pub enum WellKnownAnnotation {
        /// `java.lang.Override`.
        Override = ("java.lang", ["Override"]),
        /// `java.lang.Deprecated`.
        JavaDeprecated = ("java.lang", ["Deprecated"]),
        /// `java.lang.SuppressWarnings`.
        SuppressWarnings = ("java.lang", ["SuppressWarnings"]),
        /// `java.lang.SafeVarargs`.
        SafeVarargs = ("java.lang", ["SafeVarargs"]),
        /// `java.lang.FunctionalInterface`.
        FunctionalInterface = ("java.lang", ["FunctionalInterface"]),
        /// `java.lang.annotation.Documented`.
        Documented = ("java.lang.annotation", ["Documented"]),
        /// `kotlin.Deprecated`.
        KotlinDeprecated = ("kotlin", ["Deprecated"]),
        /// `kotlin.Suppress`.
        Suppress = ("kotlin", ["Suppress"]),
        /// `android.annotation.SuppressLint`.
        AndroidSuppressLint = ("android.annotation", ["SuppressLint"]),
        /// `kotlin.jvm.JvmStatic`.
        JvmStatic = ("kotlin.jvm", ["JvmStatic"]),
        /// `kotlin.jvm.JvmField`.
        JvmField = ("kotlin.jvm", ["JvmField"]),
        /// `kotlin.jvm.JvmOverloads`.
        JvmOverloads = ("kotlin.jvm", ["JvmOverloads"]),
        /// `kotlin.jvm.JvmName`.
        JvmName = ("kotlin.jvm", ["JvmName"]),
    }
}

impl FqName {
    /// Whether this name is `package` with `class_path`, compared segment by
    /// segment without building the dotted string.
    pub fn is_named(&self, package: &str, class_path: &[&str]) -> bool {
        self.package.as_str() == package
            && self.class_path.len() == class_path.len()
            && self
                .class_path
                .iter()
                .zip(class_path)
                .all(|(segment, expected)| segment.as_str() == *expected)
    }

    /// Whether this name is the well-known type `ty`.
    pub fn is(&self, ty: WellKnownType) -> bool {
        self.is_named(ty.package(), ty.class_path())
    }

    /// Whether this name is the well-known annotation `annotation`.
    pub fn is_annotation(&self, annotation: WellKnownAnnotation) -> bool {
        self.is_named(annotation.package(), annotation.class_path())
    }
}

impl TypeId<'_> {
    /// Whether this type is the well-known type `ty`, whichever source or
    /// class file declares it.
    pub fn is(self, db: &dyn Db, ty: WellKnownType) -> bool {
        self.fqn_ref(db).is(ty)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nested_well_known_type_matches_only_its_full_class_path() {
        let entry = FqName::from_segments("java.util", &["Map", "Entry"]);
        assert!(entry.is(WellKnownType::JavaUtilMapEntry));
        assert!(!entry.is(WellKnownType::JavaUtilMap));
        assert_eq!(
            WellKnownType::of(&entry),
            Some(WellKnownType::JavaUtilMapEntry)
        );
        assert_eq!(
            WellKnownType::JavaUtilMapEntry.qualified_name(),
            "java.util.Map.Entry"
        );
        let map = FqName::from_segments("java.util", &["Map"]);
        assert_eq!(WellKnownType::of(&map), Some(WellKnownType::JavaUtilMap));
        let other = FqName::from_segments("java.utilx", &["Map"]);
        assert_eq!(WellKnownType::of(&other), None);
    }

    #[test]
    fn every_well_known_name_maps_back_to_its_variant() {
        for &ty in WellKnownType::ALL {
            let fqn = FqName::from_segments(ty.package(), ty.class_path());
            assert_eq!(WellKnownType::of(&fqn), Some(ty));
            assert!(ty.qualified_name().ends_with(ty.simple_name()));
        }
        for &annotation in WellKnownAnnotation::ALL {
            let fqn = FqName::from_segments(annotation.package(), annotation.class_path());
            assert_eq!(WellKnownAnnotation::of(&fqn), Some(annotation));
        }
    }

    #[test]
    fn every_well_known_name_is_spelled_once() {
        let mut types: Vec<&str> = WellKnownType::ALL
            .iter()
            .map(|t| t.qualified_name())
            .collect();
        types.sort_unstable();
        let count = types.len();
        types.dedup();
        assert_eq!(types.len(), count);
        let mut annotations: Vec<&str> = WellKnownAnnotation::ALL
            .iter()
            .map(|a| a.qualified_name())
            .collect();
        annotations.sort_unstable();
        let count = annotations.len();
        annotations.dedup();
        assert_eq!(annotations.len(), count);
    }

    #[test]
    fn fq_name_and_type_id_match_well_known_types_and_annotations() {
        let db = crate::VlieDatabase::new();
        let override_fqn = FqName::from_segments("java.lang", &["Override"]);
        assert!(override_fqn.is_annotation(WellKnownAnnotation::Override));
        assert!(!override_fqn.is_annotation(WellKnownAnnotation::JavaDeprecated));

        let tid = TypeId::new(
            &db,
            crate::DeclOrigin::Bytecode,
            FqName::from_segments("java.lang", &["String"]),
        );
        assert!(tid.is(&db, WellKnownType::JavaLangString));
        assert!(!tid.is(&db, WellKnownType::JavaLangObject));
    }
}
