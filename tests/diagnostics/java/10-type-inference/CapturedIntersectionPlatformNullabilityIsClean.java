//! expect: none
//! verdict: javac 27.0.1.1 accept h=893b9c9bffaed5ad
// ===== file: org/jspecify/annotations/NonNull.java =====
package org.jspecify.annotations;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE_USE)
public @interface NonNull {}
// ===== file: CapturedIntersectionPlatformNullabilityIsClean.java =====
import org.jspecify.annotations.NonNull;

class CapturedIntersectionPlatformNullabilityIsClean {
    interface Box<T> {}

    interface Source<T extends @NonNull CharSequence & Comparable<T>> {
        Box<T> values();
    }

    static void read(Box<? extends @NonNull CharSequence> values) {}

    static void compare(Box<? extends @NonNull Comparable<?>> values) {}

    void run(Source<?> source) {
        read(source.values());
        compare(source.values());
        Box<? extends @NonNull CharSequence> values = source.values();
    }
}
