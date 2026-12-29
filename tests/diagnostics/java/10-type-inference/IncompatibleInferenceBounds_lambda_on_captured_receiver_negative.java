//! tests: J10003 lambda-on-captured-receiver
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b1ad6f559254bf7e
// A method called on a capture variable, a type variable or an intersection
// is a member of the capture of its bound (javac's `Attr.visitSelect`), so an
// implicitly typed lambda's parameter keeps that capture, as in JDA's
// `iterator.next().map(it -> ...)` on an `Iterator` of
// `? extends RestAction<? extends E>`.
import java.util.Iterator;
import java.util.function.Function;

interface Rest<T> {
    <O> Rest<O> map(Function<? super T, ? extends O> f);
}

interface Marker {}

class Use<E> {
    static <E> void take(E e) {}

    static <E> void next(Iterator<? extends Rest<? extends E>> iterator) {
        Rest<E> result = iterator.next().map(it -> {
            take(it);
            return it;
        });
    }

    static <E, R extends Rest<? extends E>> Rest<E> bounded(R rest) {
        return rest.map(it -> it);
    }

    static <E> void cast(Object value) {
        Rest<E> result = ((Rest<? extends E> & Marker) value).map(it -> {
            take(it);
            return it;
        });
    }

    static <E, R extends Rest<? extends E> & Marker> void intersection(R rest) {
        rest.map(it -> {
            take(it);
            return it;
        });
    }

    static <E, R extends Rest<? extends E>> void element(R[] rests) {
        rests[0].map(it -> {
            take(it);
            return it;
        });
    }
}
