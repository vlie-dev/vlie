//! tests: J10003 lambda-on-captured-receiver
//! expect: none
//! verdict: javac 25.0.5 accept h=fd048176168a15a7
// A method called on a capture variable, or on a type variable, is a member
// of the capture of its bound (javac's `Attr.visitSelect`), so an implicitly
// typed lambda's parameter keeps that capture, as in JDA's
// `iterator.next().map(it -> ...)` on an `Iterator` of
// `? extends RestAction<? extends E>`.
import java.util.Iterator;
import java.util.function.Function;

interface Rest<T> {
    <O> Rest<O> map(Function<? super T, ? extends O> f);
}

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
}
