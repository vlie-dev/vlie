//! tests: J08001 package-qualified-member-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e53b50ccee25e39c
package app;

interface Fn<T, R> {
    R apply(T t);
}

// `java.util.concurrent.Flow.Publisher` is the package, the top-level class
// `Flow` and its member type `Publisher` (JLS 6.5.5.2), both as a supertype
// and as a supertype's argument.
abstract class Source implements java.util.concurrent.Flow.Publisher<String> {}

final class Into<T, U> implements Fn<T, java.util.concurrent.Flow.Publisher<U>> {
    @Override
    public java.util.concurrent.Flow.Publisher<U> apply(T t) {
        return null;
    }
}

class Use {
    static java.util.concurrent.Flow.Publisher<String> direct(Source source) {
        return source;
    }

    static <T, U> Fn<T, java.util.concurrent.Flow.Publisher<U>> argument() {
        return new Into<>();
    }
}
