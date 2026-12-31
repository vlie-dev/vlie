//! tests: K12002 jsr305-unknown-meta
//! options: -Xjsr305=strict
//! verdict: kotlinc 2.5.0 reject h=25c0217ec8fb0b54 NULL_FOR_NONNULL_TYPE@82:24 NULL_FOR_NONNULL_TYPE@83:22 NULL_FOR_NONNULL_TYPE@84:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/javax/annotation/meta/When.java =====
package javax.annotation.meta;
public enum When { ALWAYS, UNKNOWN, MAYBE, NEVER }

// ===== file: classpath/lib/javax/annotation/meta/TypeQualifierNickname.java =====
package javax.annotation.meta;
import java.lang.annotation.*;
@Target(ElementType.ANNOTATION_TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface TypeQualifierNickname {}

// ===== file: classpath/lib/javax/annotation/meta/TypeQualifierDefault.java =====
package javax.annotation.meta;
import java.lang.annotation.*;
@Target(ElementType.ANNOTATION_TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface TypeQualifierDefault { ElementType[] value(); }

// ===== file: classpath/lib/javax/annotation/Nonnull.java =====
package javax.annotation;
import java.lang.annotation.*;
import javax.annotation.meta.When;
@Retention(RetentionPolicy.RUNTIME)
public @interface Nonnull { When when() default When.ALWAYS; }

// ===== file: classpath/lib/javax/annotation/ParametersAreNonnullByDefault.java =====
package javax.annotation;
import java.lang.annotation.*;
@Target(ElementType.TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface ParametersAreNonnullByDefault {}

// ===== file: api/Flexible.java =====
package api;
import javax.annotation.Nonnull;
import javax.annotation.meta.*;
@TypeQualifierNickname
@Nonnull(when = When.UNKNOWN)
public @interface Flexible {}

// ===== file: api/FlexibleParameters.java =====
package api;
import java.lang.annotation.ElementType;
import javax.annotation.Nonnull;
import javax.annotation.meta.*;
@TypeQualifierDefault(ElementType.PARAMETER)
@Nonnull(when = When.UNKNOWN)
public @interface FlexibleParameters {}

// ===== file: api/NicknameDefault.java =====
package api;
import java.lang.annotation.ElementType;
import javax.annotation.meta.TypeQualifierDefault;
@TypeQualifierDefault({ElementType.METHOD, ElementType.PARAMETER})
@Flexible
public @interface NicknameDefault {}

// ===== file: api/Api.java =====
package api;
import javax.annotation.*;
@ParametersAreNonnullByDefault
public class Api {
    public void nick(@Flexible String value) {}
    @FlexibleParameters public void method(String value) {}
    public void position(@FlexibleParameters String flexible, String strict) {}
    @NicknameDefault public String result(String value, @Nonnull String strict) {
        return value;
    }
    public void strict(String value) {}
}

// ===== file: Use.kt =====
fun use(api: api.Api) {
    api.nick(null)
    api.method(null)
    api.position(null, null) //~ K12002 jsr305-unknown-meta
    api.result(null, null) //~ K12002 jsr305-unknown-meta
    api.strict(null) //~ K12002 jsr305-unknown-meta
}
