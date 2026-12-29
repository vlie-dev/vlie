//! tests: J08001 nested-call-takes-diamond-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=150def107bda931f
// A generic call passed to a diamond whose type arguments only the target
// gives solves with the diamond (JLS 18.5.2): `instance()`'s `K` and `V`
// meet the diamond's, which the return statement's target fixes, so the
// creation is a `MapLike<K, V, StrongEntry<K, V>, StrongSegment<K, V>>`
// (guava's `MapMakerInternalMap.create`).
class MapLike<K, V, E extends MapLike.Entry<K, V, E>, S extends MapLike.Segment<K, V, E, S>> {
    interface Entry<K, V, E extends Entry<K, V, E>> {}

    static class Segment<K, V, E extends Entry<K, V, E>, S extends Segment<K, V, E, S>> {}

    interface Helper<K, V, E extends Entry<K, V, E>, S extends Segment<K, V, E, S>> {}

    static final class StrongEntry<K, V> implements Entry<K, V, StrongEntry<K, V>> {}

    static final class StrongSegment<K, V>
            extends Segment<K, V, StrongEntry<K, V>, StrongSegment<K, V>> {}

    static final class StrongHelper<K, V>
            implements Helper<K, V, StrongEntry<K, V>, StrongSegment<K, V>> {
        static <K, V> StrongHelper<K, V> instance() {
            return new StrongHelper<>();
        }
    }

    private MapLike(String builder, Helper<K, V, E, S> helper) {}

    static <K, V> MapLike<K, V, ? extends Entry<K, V, ?>, ?> create(String builder) {
        return new MapLike<>(builder, StrongHelper.instance());
    }

    static <K, V> MapLike<K, V, StrongEntry<K, V>, StrongSegment<K, V>> exact(String builder) {
        return new MapLike<>(builder, StrongHelper.instance());
    }
}
