//! tests: J10003 intersection-bounded-type-variable-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=65a8638dce62e2e3
// ===== file: org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE_USE)
public @interface Nullable {}
// ===== file: Futures.java =====
import org.jspecify.annotations.Nullable;

abstract class Future<V> {
    boolean isCancelled() {
        return false;
    }
}

interface Settable<V> {
    boolean set(V value);
}

abstract class FutureTest<F extends Future<@Nullable Integer> & Settable<@Nullable Integer>> {
    private F delegate;

    void cancelled() {
        assertCancelled(delegate, false);
    }

    private static <F extends Future<@Nullable Integer> & Settable<@Nullable Integer>>
            void assertCancelled(F future, boolean interrupted) {
        future.isCancelled();
        future.set(null);
    }
}
