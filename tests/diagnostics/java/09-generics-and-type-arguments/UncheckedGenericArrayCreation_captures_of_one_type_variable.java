//! tests: J09016 captures-of-one-type-variable
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=28a811f42daa2d3b compiler.warn.unchecked.varargs.non.reifiable.type@7:71 compiler.warn.unchecked.generic.array.creation@17:40 compiler.warn.unchecked.generic.array.creation@22:40
import java.util.Iterator;

class Iterators {
    static <I extends Iterator<?>> Iterator<I> consumingForArray(I... elements) {
//                                                                    ^ J09015
        return null;
    }

    static <T> Iterator<T> concat(Iterator<? extends Iterator<? extends T>> inputs) {
        return null;
    }

    static <T> Iterator<T> concat(Iterator<? extends T> a, Iterator<? extends T> b) {
        return concat(consumingForArray(a, b));
//                                     ^ J09016 captures-of-one-type-variable
    }

    static <T> Iterator<T> concatExact(Iterator<T> a, Iterator<? extends T> b) {
        return concat(consumingForArray(a, b));
//                                     ^ J09016 captures-of-one-type-variable
    }

    static Iterator<?> unbounded(Iterator<?> a, Iterator<?> b) {
        return consumingForArray(a, b);
    }

    static <T, U> Iterator<?> unrelated(Iterator<? extends T> a, Iterator<? extends U> b) {
        return consumingForArray(a, b);
    }
}
