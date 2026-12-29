//! tests: J11003 inner-class-with-its-own-type-parameters
//! verdict: javac 27.0.1.1 reject h=d0121cab9bf45813 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@25:17 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@26:22 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@27:20
// ===== file: classpath/lib/lib/Grid.java =====
package lib;

import java.util.Map;

public class Grid<K> {
    public class Row<V> {
        public void put(K key, V value) { }

        public void putAll(Map<? extends K, ? extends V> entries) { }

        public <T extends Map<? super K, ? super V>> void into(T target) { }
    }
}
// ===== file: Use.java =====
// An inner class with type parameters of its own keeps them apart from the
// enclosing class's: `K` is the outer type's argument and `V` the inner's.
import java.util.Map;
import lib.Grid;

class Use {
    void mismatched(Grid<String>.Row<Integer> row, Map<Integer, String> swapped) {
        row.put(1, 1); //~ J11003
        row.put("a", "b"); //~ J11003
        row.putAll(swapped); //~ J11003
    }

    void matched(
            Grid<String>.Row<Integer> row, Map<String, Integer> entries, Map<Object, Number> target) {
        row.put("a", 1);
        row.putAll(entries);
        row.into(target);
    }
}
