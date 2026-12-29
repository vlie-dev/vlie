//! tests: J07001 captured-local-named-like-an-inherited-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cebe202117321076
import java.util.Iterator;

interface Seq<T> extends Iterator<T>, Iterable<T> {
    default Iterator<T> iterator() { return this; }

    static <T> Seq<T> of(Iterator<? extends T> iterator) {
        return new Seq<T>() {
            public boolean hasNext() { return iterator.hasNext(); }
            public T next() { return iterator.next(); }
        };
    }

    static <T> Iterator<T> local(Iterator<T> iterator) {
        class Partner implements Seq<T> {
            public boolean hasNext() { return iterator.hasNext(); }
            public T next() { return iterator.next(); }
        }
        return new Partner();
    }
}
