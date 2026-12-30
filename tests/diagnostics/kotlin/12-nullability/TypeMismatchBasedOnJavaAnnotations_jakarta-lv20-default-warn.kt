//! tests: K12013 jakarta-lv20-default-warn
//! tests: K12014 jakarta-lv20-default-warn
//! verdict: kotlinc 2.4.21 accept h=c84d1f2a33c935b6 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@42:14 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@43:12
//! language-version: 2.0
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: jakarta/annotation/Nonnull.java =====
package jakarta.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nonnull {}

// ===== file: jakarta/annotation/Nullable.java =====
package jakarta.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: a/JakartaApi.java =====
package a;

import jakarta.annotation.Nonnull;
import jakarta.annotation.Nullable;

public class JakartaApi {
    public void take(@Nonnull String s) {}
    @Nullable
    public String maybe() { return null; }
}

// ===== file: usage.kt =====
import a.JakartaApi

fun jakartaLv20Warn(api: JakartaApi, s: String?): Int {
    api.take(s) //~ K12013 jakarta-lv20-default-warn
    return api.maybe().length //~ K12014 jakarta-lv20-default-warn
}
