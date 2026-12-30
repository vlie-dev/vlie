//! tests: J13020 accessible-member-type-in-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1212921af0234d2b
// A member type the superclass declares in the anonymous class's own package
// is inherited, so `Entry` in the body is that type, not the import.
// ===== file: q/Table.java =====
package q;

public interface Table {
    interface Entry {
    }
}
// ===== file: q/Base.java =====
package q;

public class Base<T> {
    static class Entry {
    }

    protected boolean evict(Entry eldest) {
        return false;
    }
}
// ===== file: q/Use.java =====
package q;

import q.Table.Entry;

class Use {
    Base<String> cache = new Base<>() {
        @Override
        protected boolean evict(Entry eldest) {
            return true;
        }
    };
}
