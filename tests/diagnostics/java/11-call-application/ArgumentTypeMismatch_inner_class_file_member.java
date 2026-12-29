//! tests: J11003 inner-class-file-member-typed-by-the-outer-variable
//! verdict: javac 27.0.1.1 reject h=430388d1cfe7fa10 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@30:27 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@31:26 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@32:27
// ===== file: classpath/lib/lib/Table.java =====
package lib;

public class Table<K> {
    public interface Action<A> {
        void run(A a);
    }

    public final class Keys {
        public void each(Action<? super K> action) {}

        public void add(K key) {}

        public <T> void pair(K key, T value) {}
    }

    public Keys keys() {
        return new Keys();
    }
}
// ===== file: Use.java =====
// The members of a class file's inner class that name its enclosing class's
// `K` take a `Table<String>`'s `String`, whether the member is generic or not.
import lib.Table;

class Use {
    void mismatched(Table<String> table, Table.Action<Integer> action) {
        table.keys().each(action); //~ J11003
        table.keys().add(1); //~ J11003
        table.keys().pair(1, "a"); //~ J11003
    }

    void matched(Table<String> table, Table.Action<Object> action) {
        table.keys().each(action);
        table.keys().add("a");
        table.keys().pair("a", 1);
    }
}
