//! tests: K12001 legacy-jspecify-null-marked-and-nonexistent-legacy-null-unmarked
//! options: -Xjspecify-annotations=strict
//! verdict: kotlinc 2.5.0 reject h=a232b75bc63fce7a ARGUMENT_TYPE_MISMATCH@54:19 ARGUMENT_TYPE_MISMATCH@56:18
// ===== file: classpath/ann/org/jspecify/nullness/NullMarked.java =====
package org.jspecify.nullness;

import java.lang.annotation.*;

@Target({ElementType.TYPE, ElementType.METHOD})
@Retention(RetentionPolicy.RUNTIME)
public @interface NullMarked {}
// ===== file: classpath/ann/org/jspecify/nullness/NullUnmarked.java =====
package org.jspecify.nullness;

import java.lang.annotation.*;

@Target({ElementType.TYPE, ElementType.METHOD})
@Retention(RetentionPolicy.RUNTIME)
public @interface NullUnmarked {}
// ===== file: classpath/ann/org/jspecify/annotations/NullUnmarked.java =====
package org.jspecify.annotations;

import java.lang.annotation.*;

@Target({ElementType.TYPE, ElementType.METHOD})
@Retention(RetentionPolicy.RUNTIME)
public @interface NullUnmarked {}
// ===== file: p/LegacyMarked.java =====
package p;

@org.jspecify.nullness.NullMarked
public class LegacyMarked {
    public String markedParam(String s) { return s; }

    @org.jspecify.annotations.NullUnmarked
    public static class ModernUnmarked {
        public String param(String s) { return s; }
    }

    @org.jspecify.nullness.NullUnmarked
    public static class NonexistentLegacyUnmarked {
        public String param(String s) { return s; }
    }
}
// ===== file: usage.kt =====
import p.LegacyMarked

fun check(
    m: LegacyMarked,
    u: LegacyMarked.ModernUnmarked,
    legacy: LegacyMarked.NonexistentLegacyUnmarked,
    nullable: String?,
) {
    m.markedParam(nullable) //~ K12001 legacy-jspecify-null-marked-and-nonexistent-legacy-null-unmarked
    u.param(nullable)
    legacy.param(nullable) //~ K12001 legacy-jspecify-null-marked-and-nonexistent-legacy-null-unmarked
}
