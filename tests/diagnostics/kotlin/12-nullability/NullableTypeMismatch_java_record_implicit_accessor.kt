//! tests: K12001 java-record-implicit-accessor-nullable
//! options: -Xjspecify-annotations=strict
//! verdict: kotlinc 2.5.0 reject h=b027407946a05ad2 INITIALIZER_TYPE_MISMATCH@45:26
// ===== file: classpath/ann/org/jspecify/annotations/NullMarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target({ElementType.TYPE, ElementType.METHOD})
@Retention(RetentionPolicy.RUNTIME)
public @interface NullMarked {}
// ===== file: classpath/ann/org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target(ElementType.TYPE_USE)
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}
// ===== file: classpath/ann/javax/annotation/CheckForNull.java =====
package javax.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface CheckForNull {}
// ===== file: p/UserRecord.java =====
package p;

import javax.annotation.CheckForNull;
import org.jspecify.annotations.*;

@NullMarked
public record UserRecord(
    String requiredName,
    @Nullable String nickname,
    @CheckForNull String declOnlyAnnotated
) {}
// ===== file: usage.kt =====
import p.UserRecord

fun check(r: UserRecord): Int {
    val req: String = r.requiredName()
    val nick: String = r.nickname() //~ K12001 java-record-implicit-accessor-nullable
    val decl: String = r.declOnlyAnnotated()
    return req.length + nick.length + decl.length
}
