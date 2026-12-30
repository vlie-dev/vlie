//! tests: K12013 bytecode-warn
//! tests: K12014 bytecode-warn
//! verdict: kotlinc 2.4.20 accept h=1945b3f5d66aa667 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@63:16 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@64:17 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@65:12
//! options: -Xjspecify-annotations=warn
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/javax/annotation/ParametersAreNonnullByDefault.java =====
package javax.annotation;

import java.lang.annotation.*;

@Target(ElementType.TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface ParametersAreNonnullByDefault {}

// ===== file: classpath/lib/org/jspecify/annotations/NullMarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface NullMarked {}

// ===== file: classpath/lib/org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target({ElementType.TYPE_USE, ElementType.METHOD})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: classpath/lib/a/BinApi.java =====
package a;

import javax.annotation.ParametersAreNonnullByDefault;

@ParametersAreNonnullByDefault
public class BinApi {
    public void accept(String s) {}
}

// ===== file: classpath/lib/a/BinMarked.java =====
package a;

import org.jspecify.annotations.NullMarked;
import org.jspecify.annotations.Nullable;

@NullMarked
public class BinMarked {
    public void take(String s) {}
    @Nullable
    public String maybe() { return null; }
}

// ===== file: usage.kt =====
import a.BinApi
import a.BinMarked

fun bytecodeWarn(api: BinApi, marked: BinMarked, s: String?): Int {
    api.accept(s) //~ K12013 bytecode-warn
    marked.take(s) //~ K12013 bytecode-warn
    return marked.maybe().length //~ K12014 bytecode-warn
}
