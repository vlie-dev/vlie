//! tests: K12002 jsr305-unknown-default
//! options: -Xjsr305=strict
//! verdict: kotlinc 2.5.0 reject h=130ae29115bbd7b1 NULL_FOR_NONNULL_TYPE@39:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/javax/annotation/meta/When.java =====
package javax.annotation.meta;
public enum When { ALWAYS, UNKNOWN, MAYBE, NEVER }

// ===== file: classpath/lib/javax/annotation/Nonnull.java =====
package javax.annotation;
import java.lang.annotation.*;
import javax.annotation.meta.When;
@Target({ElementType.METHOD, ElementType.PARAMETER})
@Retention(RetentionPolicy.RUNTIME)
public @interface Nonnull { When when() default When.ALWAYS; }

// ===== file: classpath/lib/javax/annotation/ParametersAreNonnullByDefault.java =====
package javax.annotation;
import java.lang.annotation.*;
@Target(ElementType.TYPE)
@Retention(RetentionPolicy.RUNTIME)
public @interface ParametersAreNonnullByDefault {}

// ===== file: classpath/lib/binary/Api.java =====
package binary;
import javax.annotation.*;
import javax.annotation.meta.When;
@ParametersAreNonnullByDefault
public class Api {
    public void flexible(@Nonnull(when=When.UNKNOWN) String value) {}
    public void strict(String value) {}
}

// ===== file: Use.kt =====
fun use(bin: binary.Api) {
    bin.flexible(null)
    bin.strict(null) //~ K12002 jsr305-unknown-default
}
