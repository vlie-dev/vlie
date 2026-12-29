//! tests: J08001 method-reference-argument-never-meets-a-non-functional-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3d879b5d1e3c8837
import java.util.ArrayList;
import java.util.List;
import java.util.function.BiConsumer;
import java.util.function.BinaryOperator;
import java.util.function.Supplier;
import java.util.stream.Collector;

class Bag<V> {
    List<V> finish(Iterable<? extends V> items) { return null; }

    List<V> finish(V[] items) { return null; }

    Collector<V, ArrayList<V>, List<V>> collector() {
        Supplier<ArrayList<V>> supplier = ArrayList::new;
        BiConsumer<ArrayList<V>, V> accumulator = ArrayList::add;
        BinaryOperator<ArrayList<V>> combiner = (l, r) -> { l.addAll(r); return l; };
        return Collector.of(supplier, accumulator, combiner, this::finish);
    }
}
