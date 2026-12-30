//! tests: J11006 intersection-cast-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e0626826c71adf56
// A lambda cast to `Function<Object, Object> & Serializable` is a standalone
// expression of that intersection type, a subtype of `Supplier<V>` through
// none of its components (JLS 18.2.3), so only `from(Function)` applies, as
// guava's `CacheLoader.from` does in caffeine's `CaffeinatedGuavaTest`.
import java.io.Serializable;
import java.util.function.Function;
import java.util.function.Supplier;

class Loader<K, V> {
    static <K, V> Loader<K, V> from(Function<K, V> function) {
        return null;
    }

    static <V> Loader<Object, V> from(Supplier<V> supplier) {
        return null;
    }
}

class Probe {
    void use() {
        Loader<Object, Object> intersection = Loader.from((Function<Object, Object> & Serializable) key -> key);
        Loader<Object, Object> plain = Loader.from((Function<Object, Object>) key -> key);
        Loader<Object, String> supplied = Loader.from((Supplier<String> & Serializable) () -> "");
    }
}
