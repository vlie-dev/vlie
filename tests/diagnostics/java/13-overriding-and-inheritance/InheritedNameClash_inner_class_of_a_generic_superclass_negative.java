//! tests: J13023 inner-class-of-a-generic-superclass
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b72f50df6ef2ecc3
// `TreeRow` extends `Row`, an inner class of `Tree`'s generic superclass
// `Standard`, which `Tree` reaches as `Standard<R, C, V>`: `Row.put(C, V)`
// read as a member of `TreeRow` takes `Tree`'s `C` and `V` (JLS 8.1.3,
// 8.4.8.1), so `TreeRow.put(C, V)` overrides it, as guava's
// `TreeBasedTable.TreeRow.put` overrides `StandardTable.Row.put`.
import java.util.AbstractMap;
import java.util.Map;
import java.util.Set;

class Standard<R, C, V> {
    class Row extends AbstractMap<C, V> {
        @Override
        public V put(C key, V value) {
            return null;
        }

        @Override
        public Set<Map.Entry<C, V>> entrySet() {
            return null;
        }
    }
}

class Tree<R, C, V> extends Standard<R, C, V> {
    class TreeRow extends Row {
        @Override
        public V put(C key, V value) {
            return super.put(key, value);
        }
    }
}
