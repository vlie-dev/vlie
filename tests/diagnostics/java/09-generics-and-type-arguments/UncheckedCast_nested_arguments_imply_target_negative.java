//! tests: J09012 nested-arguments-imply-target
//! xlint: unchecked
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c88161cc61436c63
import java.util.Comparator;
import java.util.List;
import java.util.Map;

class Entries<K, V> {
    static final class Pair<A, B> {}

    interface EntryComparator<K, V> extends Comparator<Pair<K, V>> {
        Comparator<K> keyComparator();
    }

    interface Listing<T> extends List<List<T>> {}

    interface Table<R, C> extends Map<R, Map<C, R>> {}

    Comparator<K> keys(Comparator<Pair<K, V>> comparator) {
        return ((EntryComparator<K, V>) comparator).keyComparator();
    }

    Listing<K> listing(List<List<K>> rows) {
        return (Listing<K>) rows;
    }

    Table<K, V> table(Map<K, Map<V, K>> cells) {
        return (Table<K, V>) cells;
    }
}
