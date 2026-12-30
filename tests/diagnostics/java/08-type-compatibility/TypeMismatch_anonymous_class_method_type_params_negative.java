//! tests: J08001 anonymous-class-method-type-params
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cfd46513e7f0a2d2
import java.util.Iterator;

abstract class AbstractIt<T> {
    abstract boolean hasNext();
    abstract T getNext();
    abstract void accept(T value);
}

interface It<T> {
    T head();

    static <T> AbstractIt<T> of(T element) {
        return new AbstractIt<T>() {
            boolean hasNext() { return true; }
            T getNext() { return element; }
            void accept(T value) { T copy = value; }
        };
    }

    static <T> AbstractIt<T> wrap(Iterator<? extends T> iterator) {
        return new AbstractIt<T>() {
            boolean hasNext() { return iterator.hasNext(); }
            T getNext() { return iterator.next(); }
            void accept(T value) {}
        };
    }

    default AbstractIt<T> self() {
        return new AbstractIt<T>() {
            boolean hasNext() { return false; }
            T getNext() { return head(); }
            void accept(T value) {}
        };
    }
}
