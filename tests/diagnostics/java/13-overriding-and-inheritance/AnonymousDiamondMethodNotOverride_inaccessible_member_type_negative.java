//! tests: J13020 inaccessible-member-type-in-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=631ae8be8cc5d823
// A class of another package does not inherit the package-private member
// type `Base.Entry`, which hides `Table.Entry`, so `Entry` in the body is the
// import and the override of `evict` is a real override.
// ===== file: q/Table.java =====
package q;

public interface Table {
    interface Entry {
    }
}
// ===== file: q/Base.java =====
package q;

public class Base<T> implements Table {
    static class Entry {
    }

    protected boolean evict(Table.Entry eldest) {
        return false;
    }
}
// ===== file: p/Use.java =====
package p;

import q.Base;
import q.Table.Entry;

class Use {
    Base<String> cache = new Base<>() {
        @Override
        protected boolean evict(Entry eldest) {
            return true;
        }
    };
}
