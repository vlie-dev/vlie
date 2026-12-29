//! tests: J10002 nullness-only-wildcard-bound-mismatch
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ab3d4be7e4cb375c
// ===== file: org/jspecify/annotations/NonNull.java =====
package org.jspecify.annotations;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE_USE)
public @interface NonNull {}
// ===== file: org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE_USE)
public @interface Nullable {}
// ===== file: Sources.java =====
import org.jspecify.annotations.NonNull;
import org.jspecify.annotations.Nullable;

class Sources {
    interface Source<T> {
        T get();
    }

    static <R> R read(Source<? extends @NonNull String> source, R fallback) {
        return fallback;
    }

    static <R> R write(Source<? super @NonNull String> sink, R fallback) {
        return fallback;
    }

    Integer run(Source<@Nullable String> nullable, Source<@Nullable Object> objects) {
        Integer read = read(nullable, 1);
        return write(objects, read);
    }
}
