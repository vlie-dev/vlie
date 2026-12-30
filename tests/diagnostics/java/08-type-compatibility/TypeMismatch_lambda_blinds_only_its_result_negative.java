//! tests: J08001 lambda-blinds-only-its-result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cbf78139fd5a915a
// A class file's `<K1 extends K, V1 extends V> Builder<K1, V1>
// weigher(Weigher<? super K1, ? super V1>)` called with `(k, v) -> 1` on a
// `Builder<Integer, Integer>`: the lambda's parameters are what `K1` and
// `V1` give it, so they resolve from their bounds first (JLS 18.5.2.2), to
// `Integer`, and the overloaded `build` keeps them, as guava's
// `CacheBuilder.weigher(...).build().asMap()` does in caffeine's
// `MemoryBenchmark`.
// ===== file: classpath/lib/lib/Weigher.java =====
package lib;

public interface Weigher<K, V> {
    int weigh(K key, V value);
}
// ===== file: classpath/lib/lib/Builder.java =====
package lib;

import java.util.concurrent.ConcurrentMap;

public final class Builder<K, V> {
    public static Builder<Object, Object> newBuilder() {
        return new Builder<>();
    }

    public Builder<K, V> maximumWeight(long weight) {
        return this;
    }

    public <K1 extends K, V1 extends V> Builder<K1, V1> weigher(Weigher<? super K1, ? super V1> weigher) {
        return null;
    }

    public <K1 extends K, V1 extends V> Cache<K1, V1> build() {
        return null;
    }

    public <K1 extends K, V1 extends V> Cache<K1, V1> build(Loader<? super K1, V1> loader) {
        return null;
    }

    public interface Cache<K, V> {
        ConcurrentMap<K, V> asMap();
    }

    public interface Loader<K, V> {
        V load(K key);
    }
}
// ===== file: Use.java =====
import java.util.Map;
import java.util.function.Supplier;
import lib.Builder;

class Use {
    @SuppressWarnings({"unchecked", "rawtypes"})
    static Builder<Integer, Integer> builder() {
        return (Builder) Builder.newBuilder();
    }

    void use() {
        var weighed = builder().maximumWeight(10).weigher((k, v) -> 1);
        Map<Integer, Integer> map = weighed.build().asMap();
        Supplier<Map<Integer, Integer>> later = () -> weighed.build().asMap();
    }
}
