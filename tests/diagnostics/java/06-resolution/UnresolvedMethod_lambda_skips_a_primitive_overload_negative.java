//! tests: J06005 lambda-skips-a-primitive-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cf68e9213c155cd7
// A lambda can't be passed for an `int`, so `oldest(int limit)` isn't
// potentially applicable to `oldest(stream -> ...)` (JLS 15.12.2.1), the
// lambda takes `oldest(Function<Stream<CacheEntry<K, V>>, T>)`'s parameter
// as its target, and its result solves `T`. The result is a `List<String>`,
// so `assertThat` picks its `Iterable` overload, as caffeine's
// `assertThat(oldest).containsExactlyElementsIn(...)` does with Truth.
import java.math.BigDecimal;
import java.util.List;
import java.util.Map;
import java.util.function.Function;
import java.util.stream.Collectors;
import java.util.stream.Stream;

interface CacheEntry<K, V> extends Map.Entry<K, V> {}

interface FixedExpiration<K, V> {
    Map<K, V> oldest(int limit);

    default <T> T oldest(Function<Stream<CacheEntry<K, V>>, T> mappingFunction) {
        throw new UnsupportedOperationException();
    }
}

class Subject {}

class IterableSubject extends Subject {
    void containsExactlyElementsIn(Iterable<?> expected) {}
}

class Probe {
    static Subject assertThat(BigDecimal actual) { return new Subject(); }

    static IterableSubject assertThat(Iterable<?> actual) { return new IterableSubject(); }

    void use(FixedExpiration<String, Integer> expiration, List<String> expected) {
        var oldest = expiration.oldest(stream -> stream.map(Map.Entry::getKey).collect(Collectors.toList()));
        assertThat(oldest).containsExactlyElementsIn(expected);
        var count = expiration.oldest(stream -> stream.count());
        long total = count + 1;
    }
}
