//! tests: J11003 captured-argument-within-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6492873f6fc0783b
// A diamond's constructor takes a wildcard-typed argument whose capture its
// class type parameters, inferred, accept: alone, in a cast, and as the arms
// of a conditional passed to a generic method.
import java.util.concurrent.CompletableFuture;

class CapturedToDiamond<K, V> {
    interface Expiry<K, V> {}
    interface Loader<K, V> {}
    interface Cache<K, V> {}

    static final class AsyncExpiry<K, V> implements Expiry<K, CompletableFuture<V>> {
        AsyncExpiry(Expiry<? super K, ? super V> delegate) {}
    }

    static class Single<K, V> implements Loader<K, V> {
        Single(Loader<K, V> loader) {}
    }

    static final class Bulk<K, V> extends Single<K, V> {
        Bulk(Loader<K, V> loader) { super(loader); }
    }

    Expiry<? super K, ? super V> expiry;

    @SuppressWarnings("unchecked")
    Expiry<K, V> getExpiry(boolean isAsync) {
        return isAsync && (expiry != null)
            ? (Expiry<K, V>) new AsyncExpiry<>(expiry)
            : (Expiry<K, V>) expiry;
    }

    static <K1, V1> Cache<K1, V1> build(Loader<? super K1, V1> loader) { return null; }

    static <K, V, K1 extends K, V1 extends V> Cache<K1, V1> make(
            Loader<? super K1, V1> loader, boolean bulk) {
        return build(bulk
            ? new Bulk<>(loader)
            : new Single<>(loader));
    }
}
