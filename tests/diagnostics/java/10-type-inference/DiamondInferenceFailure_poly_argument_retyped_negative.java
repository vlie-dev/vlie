//! tests: J10001 poly-argument-retyped-against-class-parameters
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a6c85fa149072101
// A generic method call passed to a diamond, alone or as an arm of a
// conditional, is typed against the constructor's parameter with the class
// type parameters the other arguments solve, not on its own.
import java.util.LinkedHashSet;
import java.util.Map;
import java.util.Optional;
import java.util.function.Function;
import java.util.stream.Collectors;
import java.util.stream.Stream;

class PolyArguments<K, V> {
    interface Loader<K, V> {}

    interface Eviction<K, V> {
        <T> T coldest(Function<Stream<Map.Entry<K, V>>, T> mapping);
    }

    static class Entry<K, V> {
        Entry(K key, V value, Optional<Loader<K, V>> loader) {}
    }

    Optional<Loader<K, V>> loader;

    void use(K key, V value, boolean flag, Eviction<String, Integer> eviction) {
        var entry = new Entry<>(key, value, flag ? loader : Optional.empty());
        var other = new Entry<>(key, value, flag ? Optional.empty() : loader);
        var coldest = new LinkedHashSet<>(eviction.coldest(stream ->
            stream.map(Map.Entry::getKey).collect(Collectors.toList())));
        String first = coldest.iterator().next();
    }
}
