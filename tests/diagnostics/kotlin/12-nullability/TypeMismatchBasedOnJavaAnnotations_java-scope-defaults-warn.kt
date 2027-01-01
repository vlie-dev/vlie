//! language-version: 2.4
//! tests: K12013 java-scope-defaults-warn
//! verdict: kotlinc 2.5.0 accept h=8d4dacbea6c0b8aa TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@163:12 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@164:14 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@166:14 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@177:12 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@178:14 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@180:14
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// A default that only warns replaces the strict one of an outer scope.

// ===== file: classpath/lib/javax/annotation/meta/When.java =====
package javax.annotation.meta;

public enum When { ALWAYS, UNKNOWN, MAYBE, NEVER }

// ===== file: classpath/lib/javax/annotation/meta/TypeQualifierDefault.java =====
package javax.annotation.meta;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface TypeQualifierDefault {
    ElementType[] value() default {};
}

// ===== file: classpath/lib/org/jspecify/annotations/NullMarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface NullMarked {}

// ===== file: classpath/lib/org/jspecify/annotations/NullUnmarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface NullUnmarked {}

// ===== file: classpath/lib/javax/annotation/ParametersAreNonnullByDefault.java =====
package javax.annotation;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface ParametersAreNonnullByDefault {}

// ===== file: classpath/lib/javax/annotation/ParametersAreNullableByDefault.java =====
package javax.annotation;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface ParametersAreNullableByDefault {}

// ===== file: classpath/lib/javax/annotation/Nonnull.java =====
package javax.annotation;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
public @interface Nonnull {
    javax.annotation.meta.When when() default javax.annotation.meta.When.ALWAYS;
}

// ===== file: classpath/lib/org/springframework/lang/NonNullApi.java =====
package org.springframework.lang;

import java.lang.annotation.*;

@Retention(RetentionPolicy.RUNTIME)
@javax.annotation.Nonnull
@javax.annotation.meta.TypeQualifierDefault({ElementType.METHOD, ElementType.PARAMETER})
public @interface NonNullApi {}

// ===== file: classpath/lib/lib/Outer.java =====
package lib;

@javax.annotation.ParametersAreNonnullByDefault
public class Outer {
    @org.jspecify.annotations.NullMarked
    public interface Marked { void f(String s); }
    @org.jspecify.annotations.NullUnmarked
    public interface Unmarked { void f(String s); }
    public interface Bare { void f(String s); }
}

// ===== file: classpath/lib/lib/MarkedOuter.java =====
package lib;

@org.jspecify.annotations.NullMarked
public class MarkedOuter {
    @javax.annotation.ParametersAreNonnullByDefault
    public interface Warned { void f(String s); }
    @javax.annotation.ParametersAreNullableByDefault
    public interface Nullable { void f(String s); }
    @javax.annotation.ParametersAreNonnullByDefault
    @javax.annotation.ParametersAreNullableByDefault
    public interface Contradicting { void f(String s); }
}

// ===== file: classpath/lib/lib/Both.java =====
package lib;

@org.jspecify.annotations.NullMarked
@javax.annotation.ParametersAreNullableByDefault
public interface Both { void f(String s); }

// ===== file: classpath/lib/lib/Spring.java =====
package lib;

@org.springframework.lang.NonNullApi
public interface Spring { void f(String s); }

// ===== file: src/Outer.java =====
package src;

@javax.annotation.ParametersAreNonnullByDefault
public class Outer {
    @org.jspecify.annotations.NullMarked
    public interface Marked { void f(String s); }
    @org.jspecify.annotations.NullUnmarked
    public interface Unmarked { void f(String s); }
    public interface Bare { void f(String s); }
}

// ===== file: src/MarkedOuter.java =====
package src;

@org.jspecify.annotations.NullMarked
public class MarkedOuter {
    @javax.annotation.ParametersAreNonnullByDefault
    public interface Warned { void f(String s); }
    @javax.annotation.ParametersAreNullableByDefault
    public interface Nullable { void f(String s); }
    @javax.annotation.ParametersAreNonnullByDefault
    @javax.annotation.ParametersAreNullableByDefault
    public interface Contradicting { void f(String s); }
}

// ===== file: src/Both.java =====
package src;

@org.jspecify.annotations.NullMarked
@javax.annotation.ParametersAreNullableByDefault
public interface Both { void f(String s); }

// ===== file: src/Spring.java =====
package src;

@org.springframework.lang.NonNullApi
public interface Spring { void f(String s); }

// ===== file: usage.kt =====
fun scopesLib(
    unmarked: lib.Outer.Unmarked,
    bare: lib.Outer.Bare,
    warned: lib.MarkedOuter.Warned,
    nullable: lib.MarkedOuter.Nullable,
    spring: lib.Spring,
) {
    unmarked.f(null)
    bare.f(null) //~ K12013 java-scope-defaults-warn
    warned.f(null) //~ K12013 java-scope-defaults-warn
    nullable.f(null)
    spring.f(null) //~ K12013 java-scope-defaults-warn
}

fun scopesSrc(
    unmarked: src.Outer.Unmarked,
    bare: src.Outer.Bare,
    warned: src.MarkedOuter.Warned,
    nullable: src.MarkedOuter.Nullable,
    spring: src.Spring,
) {
    unmarked.f(null)
    bare.f(null) //~ K12013 java-scope-defaults-warn
    warned.f(null) //~ K12013 java-scope-defaults-warn
    nullable.f(null)
    spring.f(null) //~ K12013 java-scope-defaults-warn
}
