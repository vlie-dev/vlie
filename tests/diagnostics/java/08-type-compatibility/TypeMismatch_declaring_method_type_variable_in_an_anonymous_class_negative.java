//! tests: J08001 declaring-method-type-variable-in-an-anonymous-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9503df5be0521a26
import static java.util.Objects.requireNonNull;

import java.util.Iterator;

abstract class Cursor<E> implements Iterator<E> {}

class Consuming {
    static <T> T same(T value) {
        return value;
    }

    @SafeVarargs
    static <I extends Iterator<?>> Iterator<I> forArray(I... elements) {
        return new Cursor<I>() {
            int index = 0;

            public boolean hasNext() {
                return index < elements.length;
            }

            public I next() {
                I result = requireNonNull(elements[index]);
                elements[index] = null;
                index++;
                return result;
            }
        };
    }

    static <N extends Number> Object wrap(N element) {
        return new Object() {
            N get() {
                N kept = same(element);
                return kept;
            }
        };
    }
}
