//! tests: J11002 captured-wildcard-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1fce3cb0f5639f49
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.function.Function;
import java.util.stream.Collector;
import java.util.stream.Stream;

class CapturedWildcardArguments {
    static Class<?> load(String n) throws ClassNotFoundException {
        return null;
    }

    static <T> T make(Class<T> c) {
        return null;
    }

    static <T> T make(String c) {
        return null;
    }

    static <T> T log(String n, Class<T> z) throws Exception {
        return make(load(n).asSubclass(z));
    }

    static <T> T direct(Class<? extends T> c) {
        return make(c);
    }

    static Object unbounded(Class<?> c) {
        return make(c);
    }

    static <T> void consume(List<T> list) {}

    static void consume(String s) {}

    static void lowerBounded(List<? super Integer> list) {
        consume(list);
    }

    static <T> Collector<T, ArrayList<T>, ? extends List<T>> collector() {
        return null;
    }

    static void nil() {
        List<?> a = Stream.empty().collect(collector());
    }

    static <K, V extends K> Collector<V, ArrayList<V>, ? extends Map<K, V>> mapper(
            Function<? super V, ? extends K> f) {
        return null;
    }

    static void keyed() {
        Map<Integer, Integer> m = Stream.of(1, 2, 3).collect(mapper(i -> i * 2));
    }
}
