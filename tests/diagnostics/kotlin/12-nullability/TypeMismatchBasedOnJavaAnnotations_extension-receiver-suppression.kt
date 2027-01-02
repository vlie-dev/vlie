//! options: -Xjspecify-annotations=warn
//! tests: K12013 extension-receiver-compiler-suppression
//! varies: compiler suppression names select individual extension warning occurrences
//! verdict: kotlinc 2.5.0 accept h=e88ceaf758e80fcd TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@35:5 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@36:5 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@41:5 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@42:5
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
public @interface Nullable {}

// ===== file: a/Box.java =====
package a;

import org.jspecify.annotations.Nullable;

public class Box<T> {
    public static @Nullable Box<@Nullable String> maybeElements() { return null; }
}

// ===== file: usage.kt =====
import a.Box

fun Box<String>?.text() {}
val Box<String>?.prop: Int get() = 0

@Suppress("RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS")
fun receiverSuppressed() {
    Box.maybeElements().text()
    Box.maybeElements().prop
    Box.maybeElements()?.text() //~ K12013 extension-receiver-compiler-name-distinction
    Box.maybeElements()?.prop //~ K12013 extension-receiver-compiler-name-distinction
}

@Suppress("TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS")
fun typeSuppressed() {
    Box.maybeElements().text() //~ K12013 extension-receiver-compiler-name-distinction
    Box.maybeElements().prop //~ K12013 extension-receiver-compiler-name-distinction
    Box.maybeElements()?.text()
    Box.maybeElements()?.prop
}
