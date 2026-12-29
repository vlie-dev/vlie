//! tests: J08001 member-type-by-type-import-on-demand
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e159db032ce2485f
package app;

import java.util.concurrent.Flow.*;

interface Fn<T, R> {
    R apply(T t);
}

// `Publisher` is `Flow`'s member type, brought in by the on-demand import of
// the class `Flow` (JLS 7.5.2), both as a supertype and as a supertype's
// argument.
abstract class Source implements Publisher<String> {}

final class Into<T, U> implements Fn<T, Publisher<U>> {
    @Override
    public Publisher<U> apply(T t) {
        return null;
    }
}

class Use {
    static Publisher<String> direct(Source source) {
        return source;
    }

    static <T, U> Fn<T, Publisher<U>> argument() {
        return new Into<>();
    }
}
