//! tests: J30001 lambda-rules-out-non-functional-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1218b56ff5ba9015
// ===== file: lib/Body.java =====
package lib;

import java.util.function.Consumer;
import java.util.function.Function;

public interface Body<B> {
    interface Matcher<T> {
        boolean matches(Object o);

        void describe(StringBuilder b);
    }

    @Deprecated(forRemoval = true)
    <R> Body<B> value(Function<B, R> mapper, Matcher<? super R> matcher);

    <R> Body<B> value(Function<B, R> mapper, Consumer<? super R> consumer);

    @Deprecated(forRemoval = true)
    Body<B> value(Matcher<? super B> matcher);

    Body<B> value(Consumer<B> consumer);
}
// ===== file: Use.java =====
// A lambda is potentially compatible only with a functional interface
// (JLS 15.12.2.1), and an interface with two abstract methods, as
// Hamcrest's `Matcher`, is none, so the overloads taking one are no
// candidates and the deprecated methods are never selected.
import lib.Body;

class Use {
    void m(Body<String> b) {
        b.value(String::length, v -> { int n = v; });
        b.value(v -> { int n = v.length(); });
    }
}
