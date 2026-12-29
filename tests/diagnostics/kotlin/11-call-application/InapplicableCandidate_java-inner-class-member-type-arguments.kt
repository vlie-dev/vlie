//! tests: K11003 java-inner-class-member-type-arguments
//! verdict: kotlinc 2.4.20 reject h=8c86a8559dbc2649 INITIALIZER_TYPE_MISMATCH@25:23 INITIALIZER_TYPE_MISMATCH@26:24
// ===== file: lib/Grid.java =====
package lib;

public class Grid<K extends CharSequence> {
    public class Row<V extends Number> {
        public String pick(K key) {
            return "";
        }

        public Integer pick(V value) {
            return 0;
        }
    }
}
// ===== file: main.kt =====
// `K` is the outer type's argument and `V` the inner's, so each argument
// selects its own overload.
package app

import lib.Grid

fun mismatched(row: Grid<String>.Row<Int>) {
    val number: Int = row.pick("a") //~ K08001
    val text: String = row.pick(1) //~ K08001
}

fun matched(row: Grid<String>.Row<Int>) {
    val text: String? = row.pick("a")
    val number: Int? = row.pick(1)
}
