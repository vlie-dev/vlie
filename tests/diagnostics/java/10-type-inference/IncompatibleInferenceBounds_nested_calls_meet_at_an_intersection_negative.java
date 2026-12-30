//! tests: J10002 nested-calls-meet-at-an-intersection
//! expect: none
//! verdict: javac 27.0.1.1 accept h=632a3e4f2198cb56
// Two nested generic calls whose own variables reach the enclosing `T` from
// below: `T` is the least upper bound of two enums sharing an interface,
// `Enum<?> & Impl`, a type with no nullness, so each nested variable meets
// it (guava's `uniqueIndex(concat(asList(...), asList(...)), ...)`).
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.function.Function;

class Intersections {
    interface Impl {}

    enum A implements Impl { X }

    enum B implements Impl { Y }

    static <T> List<T> listOf(T a) {
        return null;
    }

    static <T> void pair(List<? extends T> a, List<? extends T> b) {}

    static <T> Iterable<T> concat(Iterable<? extends T> a, Iterable<? extends T> b) {
        return null;
    }

    static <K, V> Map<K, V> uniqueIndex(Iterable<V> values, Function<? super V, K> keys) {
        return null;
    }

    static <K, V> Map<K, V> uniqueIndex(Iterator<V> values, Function<? super V, K> keys) {
        return null;
    }

    static Function<Object, String> name() {
        return null;
    }

    void run() {
        pair(listOf(A.X), listOf(B.Y));
        Map<String, Impl> byName = uniqueIndex(concat(listOf(A.X), listOf(B.Y)), name());
    }
}
