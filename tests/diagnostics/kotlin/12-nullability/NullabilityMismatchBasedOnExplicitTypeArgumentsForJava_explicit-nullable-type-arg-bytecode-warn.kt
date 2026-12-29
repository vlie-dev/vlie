//! tests: K12016 explicit-nullable-type-arg-bytecode-warn
//! verdict: kotlinc 2.4.20 accept h=716fb0055113c440 NULLABILITY_MISMATCH_BASED_ON_EXPLICIT_TYPE_ARGUMENTS_FOR_JAVA@17:49
//! options: -XXLanguage:-DontMakeExplicitNullableJavaTypeArgumentsFlexible
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/a/BinBox.java =====
package a;

public class BinBox {
    public static <T> T id(T value) { return value; }
}

// ===== file: usage.kt =====
import a.BinBox

fun explicitNullableTypeArgBytecode(): String = BinBox.id<String?>(null) //~ K12016 explicit-nullable-type-arg-bytecode-warn
