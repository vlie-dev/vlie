//! tests: J11003 functional-argument-type-not-fed-back-as-a-constraint
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ceff312564244194
// A nested generic call holding a lambda or an inexact method reference is
// checked against each candidate's parameter with its own variables open. The
// function type it would get with no target never becomes a constraint:
// `build(key -> value)` passed to an overloaded constructor is a
// `LoadingCache<Object, Object>` (spring's `CaffeineCacheTests`), and
// `firstRunOf(Ann::index)` is a `Predicate<Ann<A>>` for the stream's element
// (spring's `AnnotationJmxAttributeSource`).
import java.lang.annotation.Annotation;
import java.util.function.Function;
import java.util.function.Predicate;
import java.util.stream.Stream;

class FunctionalArgumentTypeNotFedBack {
    interface Cache<K, V> {}

    interface LoadingCache<K, V> extends Cache<K, V> {}

    interface AsyncCache<K, V> {}

    interface CacheLoader<K, V> {
        V load(K key) throws Exception;
    }

    static final class Caffeine<K, V> {
        static Caffeine<Object, Object> newBuilder() {
            return new Caffeine<>();
        }

        <K1 extends K, V1 extends V> Cache<K1, V1> build() {
            return null;
        }

        <K1 extends K, V1 extends V> LoadingCache<K1, V1> build(CacheLoader<? super K1, V1> loader) {
            return null;
        }
    }

    static class CaffeineCache {
        CaffeineCache(String name, Cache<Object, Object> cache) {}

        CaffeineCache(String name, Cache<Object, Object> cache, boolean allowNull) {}

        CaffeineCache(String name, AsyncCache<Object, Object> cache, boolean allowNull) {}
    }

    void cache() {
        String value = "value";
        CaffeineCache cache = new CaffeineCache("name", Caffeine.newBuilder().build(key -> value));
    }

    interface Ann<A extends Annotation> {
        int index();
    }

    static final class Predicates {
        static <A extends Annotation> Predicate<Ann<A>> firstRunOf(Function<? super Ann<A>, ?> classifier) {
            return null;
        }
    }

    interface Anns {
        <A extends Annotation> Stream<Ann<A>> stream(Class<A> type);

        <A extends Annotation> Stream<Ann<A>> stream(String type);
    }

    void annotations(Stream<Ann<Deprecated>> exact, Anns anns, Class<? extends Annotation> type) {
        exact.filter(Predicates.firstRunOf(Ann::index));
        anns.stream(type).filter(Predicates.firstRunOf(Ann::index));
    }
}
