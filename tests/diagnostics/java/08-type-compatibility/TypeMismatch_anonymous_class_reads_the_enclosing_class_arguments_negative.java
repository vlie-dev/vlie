//! tests: J08001 anonymous-class-reads-the-enclosing-class-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a82736462b4b17e2
import java.util.function.Function;

interface Partial<T, R> extends Function<T, R> {
    boolean isDefinedAt(T value);
}

interface Sequence<T> extends Partial<Integer, T> {
    T get(int index);
}

abstract class Holder<T> {
    T first;
}

interface Indexed<T> extends Sequence<T> {
    default Partial<Integer, T> asPartial() {
        return new Partial<Integer, T>() {
            @Override
            public T apply(Integer index) {
                return get(index);
            }

            @Override
            public boolean isDefinedAt(Integer index) {
                return index >= 0;
            }
        };
    }
}

class Box<E> extends Holder<E> {
    Function<Integer, E> reader() {
        return new Function<Integer, E>() {
            @Override
            public E apply(Integer ignored) {
                return first;
            }
        };
    }
}
