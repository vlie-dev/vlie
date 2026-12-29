//! tests: J06005 method-found-on-type-parameter-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0da539c74c5a1e78
import java.util.Map;
import java.util.function.Supplier;
import java.util.function.Function;
import java.util.Objects;

class TupleTP<A, B> {
    public final A _1;
    public final B _2;
    TupleTP(A a, B b) { _1 = a; _2 = b; }
}

interface ValueTP<T> extends Iterable<T> {
    T get();
    boolean isEmpty();
    boolean isSingleValued();

    default <K, V, MAP extends Map<K, V>> MAP toJavaMap(Supplier<MAP> factory, Function<? super T, ? extends TupleTP<? extends K, ? extends V>> f) {
        Objects.requireNonNull(f, "f is null");
        final MAP map = factory.get();
        if (!isEmpty()) {
            if (isSingleValued()) {
                final TupleTP<? extends K, ? extends V> entry = f.apply(get());
                map.put(entry._1, entry._2);
            } else {
                for (T a : this) {
                    final TupleTP<? extends K, ? extends V> entry = f.apply(a);
                    map.put(entry._1, entry._2);
                }
            }
        }
        return map;
    }
}
