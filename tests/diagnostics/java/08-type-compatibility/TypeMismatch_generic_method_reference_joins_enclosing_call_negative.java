//! tests: J08001 generic-method-reference-joins-enclosing-call
//! expect: none
//! verdict: javac 27.0.1.1 accept h=298b8c6aa22805ad
import java.lang.annotation.Annotation;
import java.util.List;
import java.util.function.BiFunction;
import java.util.function.Function;

class Value<T extends Annotation> {}

interface Metadata {
    <T extends Annotation> List<Value<T>> valuesByName(String name);
    <T extends Annotation> List<Value<T>> valuesByType(Class<T> type);
}

class Probe {
    <T extends Annotation> List<Value<T>> byName(String name) {
        return merge(name, Metadata::valuesByName);
    }

    <T extends Annotation> List<Value<T>> byType(Class<T> type) {
        return merge(type, Metadata::valuesByType);
    }

    <E> List<E> firsts(List<List<E>> lists) {
        return apply(lists, Probe::first);
    }

    static <E> E first(List<E> list) {
        return list.get(0);
    }

    static <A, R> R apply(A a, Function<A, R> f) {
        return f.apply(a);
    }

    private <T extends Annotation, V> List<Value<T>> merge(V key, BiFunction<Metadata, V, List<Value<T>>> fn) {
        return null;
    }
}
