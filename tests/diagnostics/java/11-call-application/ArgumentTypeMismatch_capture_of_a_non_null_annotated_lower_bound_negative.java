//! tests: J11003 capture-of-a-non-null-annotated-lower-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5e63a1cc6ef09833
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
// ===== file: Eq.java =====
import org.jspecify.annotations.NonNull;
import org.jspecify.annotations.Nullable;

abstract class Equivalence<T> {
    abstract int hash(@Nullable T t);
}

final class Wrapper<T extends @Nullable Object> {
    private final Equivalence<? super @NonNull T> equivalence;
    private final T reference;

    Wrapper(Equivalence<? super @NonNull T> equivalence, T reference) {
        this.equivalence = equivalence;
        this.reference = reference;
    }

    @Override
    public int hashCode() {
        return equivalence.hash(reference);
    }
}
