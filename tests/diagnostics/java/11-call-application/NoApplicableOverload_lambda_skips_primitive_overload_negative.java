//! tests: J11002 lambda-skips-primitive-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b757bc1042f5af52
// A primitive parameter is no functional interface, so `coldest(int)` is no
// candidate for a lambda argument (JLS 15.12.2.1), and the call passed to a
// diamond selects `coldest(Function)`.
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Map;
import java.util.function.Function;
import java.util.stream.Collector;
import java.util.stream.Collectors;
import java.util.stream.Stream;

class PrimitiveOverload {
    @Target(ElementType.TYPE_USE) @interface Nullable {}

    interface CacheEntry<K, V> extends Map.Entry<K, V> {}

    interface Eviction<K, V> {
        Map<K, V> coldest(int limit);

        default <T extends @Nullable Object> T coldest(
            Function<Stream<CacheEntry<K, V>>, T> mappingFunction) {
            return null;
        }
    }

    static <E> Collector<E, ?, List<E>> toList() { return Collectors.toList(); }

    void f(Eviction<String, Integer> eviction) {
        var coldest = new LinkedHashSet<>(eviction.coldest(stream ->
            stream.map(Map.Entry::getKey).collect(toList())));
        var other = new LinkedHashSet<>(eviction.coldest(stream ->
            stream.map(CacheEntry::getKey).collect(Collectors.toList())));
    }
}
