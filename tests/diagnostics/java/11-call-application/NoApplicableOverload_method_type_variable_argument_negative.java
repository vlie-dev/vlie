//! tests: J11002 method-type-variable-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9b4cff576119cdbc
import java.util.Iterator;

final class Frozen<E> {
    static final class Builder<E> {
        Builder<E> add(E element) {
            return this;
        }

        Frozen<E> build() {
            return new Frozen<>();
        }
    }

    static <E> Frozen<E> copyOf(Iterator<? extends E> elements) {
        E first = elements.next();
        return new Frozen.Builder<E>().add(first).build();
    }
}

abstract class Range<C extends Comparable> {
    final Range<C> subSet(C from, C to) {
        return subSetImpl(from, true, to, false);
    }

    abstract Range<C> subSetImpl(C from, boolean fromInclusive, C to, boolean toInclusive);
}
