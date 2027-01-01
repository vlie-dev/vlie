//! language-version: 2.4
//! tests: K12002 java-scope-defaults
//! verdict: kotlinc 2.5.0 reject h=950bbc06abc5be1b NULL_FOR_NONNULL_TYPE@152:14 NULL_FOR_NONNULL_TYPE@155:21 NULL_FOR_NONNULL_TYPE@156:12 NULL_FOR_NONNULL_TYPE@166:14 NULL_FOR_NONNULL_TYPE@169:21 NULL_FOR_NONNULL_TYPE@170:12
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// The innermost scope with a default decides. Of two defaults in one scope,
// a strict one prevails over a warning, and two of one strength that
// contradict each other leave the outer default.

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

// ===== file: usage.kt =====
fun scopesLib(
    marked: lib.Outer.Marked,
    unmarked: lib.Outer.Unmarked,
    nullable: lib.MarkedOuter.Nullable,
    contradicting: lib.MarkedOuter.Contradicting,
    both: lib.Both,
) {
    marked.f(null) //~ K12002 java-scope-defaults
    unmarked.f(null)
    nullable.f(null)
    contradicting.f(null) //~ K12002 java-scope-defaults
    both.f(null) //~ K12002 java-scope-defaults
}

fun scopesSrc(
    marked: src.Outer.Marked,
    unmarked: src.Outer.Unmarked,
    nullable: src.MarkedOuter.Nullable,
    contradicting: src.MarkedOuter.Contradicting,
    both: src.Both,
) {
    marked.f(null) //~ K12002 java-scope-defaults
    unmarked.f(null)
    nullable.f(null)
    contradicting.f(null) //~ K12002 java-scope-defaults
    both.f(null) //~ K12002 java-scope-defaults
}
