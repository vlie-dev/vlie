//! tests: J11006 wildcard-argument-outside-a-nested-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bce5d7ac85d15123
import java.util.Iterator;

interface Chain<T> extends Iterator<T>, Iterable<T> {
    @SafeVarargs
    static <T> Chain<T> concat(Iterable<? extends T>... iterables) { return null; }

    static <T> Chain<T> concat(Iterable<? extends Iterable<? extends T>> iterables) { return null; }

    default Chain<T> concat(Iterator<? extends T> that) { return null; }

    static <T> Chain<T> of(T value) { return null; }

    static void use(Object first, Chain<?> rest) {
        Chain.of(first).concat(rest);
    }
}
