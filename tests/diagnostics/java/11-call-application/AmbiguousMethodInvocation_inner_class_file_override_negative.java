//! tests: J11006 inner-class-file-override-is-one-signature
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7da7eedb2eb9c001
// ===== file: classpath/lib/lib/Table.java =====
package lib;

public class Table<K> {
    public interface Action<A> {
        void run(A a);
    }

    public interface Test<A> {
        boolean test(A a);
    }

    public interface Items<A> {
        <T extends Action<? super A>> T each(T action);

        <T extends Test<? super A>> T each(T test);
    }

    public final class Keys implements Items<K> {
        @Override
        public <T extends Action<? super K>> T each(T action) {
            return action;
        }

        @Override
        public <T extends Test<? super K>> T each(T test) {
            return test;
        }
    }

    public Keys keys() {
        return new Keys();
    }
}
// ===== file: Use.java =====
// `Keys` declares no type parameter and names its enclosing class's `K` in
// both `each` bounds. Through a `Table<String>.Keys` each bound reads
// `String`, so each method overrides the `Items<String>` one it implements,
// and an `Action` argument leaves one `each`.
import lib.Table;

class Use {
    Table.Action<Object> any(Table<String> table, Table.Action<Object> action) {
        return table.keys().each(action);
    }

    Table.Action<? super String> lower(
            Table<String> table, Table.Action<? super String> action) {
        return table.keys().each(action);
    }

    Table.Action<String> named(Table<String>.Keys keys, Table.Action<String> action) {
        return keys.each(action);
    }
}
