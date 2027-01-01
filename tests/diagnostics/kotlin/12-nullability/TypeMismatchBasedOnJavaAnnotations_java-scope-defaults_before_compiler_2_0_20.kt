//! language-version: 2.0
//! kotlin-compiler: 2.0.0
//! tests: K12013 java-scope-defaults
//! verdict: kotlinc 2.0.0 accept h=cfcae46bb9f3c502 NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@167:14 NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@168:16 NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@169:12 NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@170:14 NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@174:14 NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@187:14 NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@188:16 NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@189:12 NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@190:14 NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@194:14
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// A compiler before 2.0.20 takes the last default of one scope and doesn't
// read `@NullUnmarked`.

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
    marked: lib.Outer.Marked,
    unmarked: lib.Outer.Unmarked,
    bare: lib.Outer.Bare,
    warned: lib.MarkedOuter.Warned,
    nullable: lib.MarkedOuter.Nullable,
    contradicting: lib.MarkedOuter.Contradicting,
    both: lib.Both,
    spring: lib.Spring,
) {
    marked.f(null) //~ K12013 java-scope-defaults
    unmarked.f(null) //~ K12013 java-scope-defaults
    bare.f(null) //~ K12013 java-scope-defaults
    warned.f(null) //~ K12013 java-scope-defaults
    nullable.f(null)
    contradicting.f(null)
    both.f(null)
    spring.f(null) //~ K12013 java-scope-defaults
}

fun scopesSrc(
    marked: src.Outer.Marked,
    unmarked: src.Outer.Unmarked,
    bare: src.Outer.Bare,
    warned: src.MarkedOuter.Warned,
    nullable: src.MarkedOuter.Nullable,
    contradicting: src.MarkedOuter.Contradicting,
    both: src.Both,
    spring: src.Spring,
) {
    marked.f(null) //~ K12013 java-scope-defaults
    unmarked.f(null) //~ K12013 java-scope-defaults
    bare.f(null) //~ K12013 java-scope-defaults
    warned.f(null) //~ K12013 java-scope-defaults
    nullable.f(null)
    contradicting.f(null)
    both.f(null)
    spring.f(null) //~ K12013 java-scope-defaults
}
