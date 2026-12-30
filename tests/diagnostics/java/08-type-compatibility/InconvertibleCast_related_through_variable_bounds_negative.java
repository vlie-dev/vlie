//! tests: J08007 related-through-variable-bounds
//! expect: none
//! verdict: javac 27.0.1.1 accept h=376ae8b62aa3a496
import java.util.concurrent.CompletableFuture;

class Casts<K, V> {
    interface Weigher<K, V> {
        int weigh(K key, V value);
    }

    static final class AsyncWeigher<K, V> implements Weigher<K, CompletableFuture<V>> {
        AsyncWeigher(Weigher<K, V> delegate) {}

        public int weigh(K key, CompletableFuture<V> value) {
            return 0;
        }
    }

    interface Listener<K, V> {
        void removed(K key, V value);
    }

    static final class AsyncListener<K, V> implements Listener<K, CompletableFuture<V>> {
        public void removed(K key, CompletableFuture<V> value) {}
    }

    static class Cache<K, V> {
        Listener<K, V> listener() {
            return null;
        }
    }

    abstract static class Builder<M extends Casts<?, ?>, B extends Builder<M, B>> {}

    private static class PrivateBuilder extends Builder<Casts<?, ?>, PrivateBuilder> {}

    @SuppressWarnings("unchecked")
    <K1 extends K, V1 extends V> Weigher<K1, V1> weigher(Weigher<K1, V1> delegate) {
        Weigher<K1, V1> created = (Weigher<K1, V1>) new AsyncWeigher<>(delegate);
        AsyncWeigher<K1, V1> async = new AsyncWeigher<>(delegate);
        return (Weigher<K1, V1>) async;
    }

    @SuppressWarnings("unchecked")
    <M extends Casts<?, ?>, B extends Builder<M, B>> Builder<M, B> rebuild() {
        return (Builder<M, B>) new PrivateBuilder();
    }

    Object listener(Cache<?, ?> cache) {
        var listener = cache.listener();
        return (AsyncListener<?, ?>) listener;
    }
}
