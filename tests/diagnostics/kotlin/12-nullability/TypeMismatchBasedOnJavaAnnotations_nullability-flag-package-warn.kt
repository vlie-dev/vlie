//! tests: K12013 nullability-flag-package-warn
//! tests: K12014 nullability-flag-package-warn
//! verdict: kotlinc 2.4.20 accept h=4f057bafdef82ebc TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@42:12 RECEIVER_NULLABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@43:12
//! options: -Xnullability-annotations=@javax.annotation:warn
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: javax/annotation/Nonnull.java =====
package javax.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nonnull {}

// ===== file: javax/annotation/Nullable.java =====
package javax.annotation;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nullable {}

// ===== file: a/Direct.java =====
package a;

import javax.annotation.Nonnull;
import javax.annotation.Nullable;

public class Direct {
    public void take(@Nonnull String s) {}
    @Nullable
    public String maybe() { return null; }
}

// ===== file: usage.kt =====
import a.Direct

fun packageFlagWarn(d: Direct, s: String?): Int {
    d.take(s) //~ K12013 nullability-flag-package-warn
    return d.maybe().length //~ K12014 nullability-flag-package-warn
}
