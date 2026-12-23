// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The eight JVM primitive types.

/// A JVM primitive type. Always canonically `NotNull` when wrapped in a
/// [`crate::Type`] — primitives have no null representation.
///
/// `void`/Java's unit-like return type is `TypeKind::Unit`, not a variant
/// here: it is not a value-carrying primitive.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PrimitiveType {
    Boolean,
    Byte,
    Short,
    Int,
    Long,
    Float,
    Double,
    Char,
}

impl PrimitiveType {
    /// Every primitive type.
    pub const ALL: [Self; 8] = [
        Self::Boolean,
        Self::Byte,
        Self::Short,
        Self::Int,
        Self::Long,
        Self::Float,
        Self::Double,
        Self::Char,
    ];

    /// Fully-qualified name of the boxed wrapper class, e.g. `java.lang.Integer`.
    pub fn boxed_class_name(self) -> &'static str {
        match self {
            PrimitiveType::Boolean => "java.lang.Boolean",
            PrimitiveType::Byte => "java.lang.Byte",
            PrimitiveType::Short => "java.lang.Short",
            PrimitiveType::Int => "java.lang.Integer",
            PrimitiveType::Long => "java.lang.Long",
            PrimitiveType::Float => "java.lang.Float",
            PrimitiveType::Double => "java.lang.Double",
            PrimitiveType::Char => "java.lang.Character",
        }
    }

    /// The simple name of the Kotlin value type this primitive represents on
    /// the JVM, `Int` for `int`.
    pub fn kotlin_name(self) -> &'static str {
        match self {
            PrimitiveType::Boolean => "Boolean",
            PrimitiveType::Byte => "Byte",
            PrimitiveType::Short => "Short",
            PrimitiveType::Int => "Int",
            PrimitiveType::Long => "Long",
            PrimitiveType::Float => "Float",
            PrimitiveType::Double => "Double",
            PrimitiveType::Char => "Char",
        }
    }

    /// The primitive the wrapper class `name` boxes, `Int` for
    /// `java.lang.Integer`.
    pub fn from_boxed_class_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|primitive| primitive.boxed_class_name() == name)
    }

    /// The primitive that represents the value type `kotlin.<name>` on the
    /// JVM.
    pub fn from_kotlin_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|primitive| primitive.kotlin_name() == name)
    }

    /// Name of the Kotlin specialized array class for this primitive's
    /// component type, e.g. `kotlin.IntArray` for `int[]` in Java.
    pub fn kotlin_array_class_name(self) -> &'static str {
        match self {
            PrimitiveType::Boolean => "kotlin.BooleanArray",
            PrimitiveType::Byte => "kotlin.ByteArray",
            PrimitiveType::Short => "kotlin.ShortArray",
            PrimitiveType::Int => "kotlin.IntArray",
            PrimitiveType::Long => "kotlin.LongArray",
            PrimitiveType::Float => "kotlin.FloatArray",
            PrimitiveType::Double => "kotlin.DoubleArray",
            PrimitiveType::Char => "kotlin.CharArray",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxed_class_name_matches_java_lang() {
        assert_eq!(PrimitiveType::Int.boxed_class_name(), "java.lang.Integer");
        assert_eq!(
            PrimitiveType::Char.boxed_class_name(),
            "java.lang.Character"
        );
    }

    #[test]
    fn kotlin_array_class_name_matches_specialized_array() {
        assert_eq!(
            PrimitiveType::Int.kotlin_array_class_name(),
            "kotlin.IntArray"
        );
        assert_eq!(
            PrimitiveType::Boolean.kotlin_array_class_name(),
            "kotlin.BooleanArray"
        );
    }
}
