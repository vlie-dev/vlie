//! tests: J10002 generic-call-argument-under-a-super-wildcard
//! expect: none
//! verdict: javac 27.0.1.1 accept h=da753cf779338977
import java.lang.reflect.Type;

interface Pred<T> {
    boolean apply(T t);
}

class Bounds {
    static <T> Pred<T> not(Pred<T> p) {
        return null;
    }

    static <T> Pred<T> equalTo(T target) {
        return null;
    }

    static <T> Iterable<T> filter(Iterable<T> items, Pred<? super T> keep) {
        return items;
    }

    static <T> Iterable<T> filter(Iterable<?> items, Class<T> type) {
        return null;
    }

    static Iterable<Type> upper(Iterable<Type> bounds) {
        return filter(bounds, not(equalTo(Object.class)));
    }

    static Iterable<Number> numbers(Iterable<Number> values) {
        return filter(values, equalTo(1));
    }

    static void statement(Iterable<Type> bounds) {
        filter(bounds, not(equalTo("x")));
    }
}
