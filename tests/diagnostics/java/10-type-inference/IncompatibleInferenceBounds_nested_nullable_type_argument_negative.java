//! tests: J10002 nested-nullable-type-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=be70c0b735a4e515
// ===== file: org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE_USE)
public @interface Nullable {}
// ===== file: Factories.java =====
import java.util.function.Supplier;
import org.jspecify.annotations.Nullable;

class Factories {
    interface Plain<T> {
        T create(Supplier<String> message);
    }

    interface Annotated<T> {
        T create(Supplier<@Nullable String> message);
    }

    static <E> E plain(Plain<E> factory) {
        return null;
    }

    static <E> E annotated(Annotated<E> factory) {
        return null;
    }

    private static AssertionError fromPlain(Supplier<String> message) {
        return null;
    }

    private static AssertionError fromAnnotated(Supplier<@Nullable String> message) {
        return null;
    }

    static Object a() {
        return plain(Factories::fromPlain);
    }

    static Object b() {
        return annotated(Factories::fromAnnotated);
    }
}
