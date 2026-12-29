//! tests: J11006 null-lambda-result
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6b08baa28f42080f
interface MutableEntry<K, V> {
    void setValue(V value);
}

interface EntryProcessor<K, V, T> {
    T process(MutableEntry<K, V> entry, Object... arguments);
}

interface Cache<K, V> {
    <T> T invoke(K key, EntryProcessor<K, V, T> processor, Object... arguments);
}

class Subject {}

class ComparableSubject<T extends Comparable<?>> extends Subject {}

class ThrowableSubject extends Subject {}

class Truth {
    static Subject assertThat(Object actual) {
        return null;
    }

    static <T extends Comparable<?>> ComparableSubject<T> assertThat(T actual) {
        return null;
    }

    static ThrowableSubject assertThat(Throwable actual) {
        return null;
    }
}

class Use {
    void m(Cache<Integer, Integer> cache) {
        var result = cache.invoke(1, (entry, args) -> {
            entry.setValue(1);
            return null;
        });
        Truth.assertThat(result);
        var expression = cache.invoke(1, (entry, args) -> null);
        Truth.assertThat(expression);
        var thrown = cache.invoke(1, (entry, args) -> {
            throw new IllegalStateException();
        });
        Truth.assertThat(thrown);
        Thread targeted = cache.invoke(1, (entry, args) -> null);
    }
}
