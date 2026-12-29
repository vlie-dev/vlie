//! tests: J13023 erased-type-variable-override
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e133c900a33f81a4
interface LocalCache<K, V> {
    V getIfPresent(K key, boolean recordStats);

    void invalidateAll(Iterable<? extends Object> keys);
}

class BoundedCache<K, V> implements LocalCache<K, V> {
    @Override
    public V getIfPresent(Object key, boolean recordStats) {
        return null;
    }

    @Override
    public void invalidateAll(Iterable<?> keys) {}
}

interface Weigher<K, V> {
    int weigh(K key, V value);
}

final class ConstantWeigher<K, V> implements Weigher<K, V> {
    @Override
    public int weigh(Object key, Object value) {
        return 1;
    }
}

abstract class Deserializer<T> {
    public T deserialize(String input, T intoValue) {
        return intoValue;
    }
}

class Converting<T> extends Deserializer<T> {
    @Override
    public T deserialize(String input, Object intoValue) {
        return null;
    }
}
