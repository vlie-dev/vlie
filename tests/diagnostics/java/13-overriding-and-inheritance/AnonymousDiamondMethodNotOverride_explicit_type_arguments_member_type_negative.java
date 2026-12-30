//! tests: J13020 inaccessible-member-type-in-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=714aa1537ead4c58
// An anonymous class with explicit type arguments inherits the public member
// type of its superclass in another package, which the same-named class of the
// using package doesn't shadow, and not the package-private one that hides it.
// ===== file: q/Table.java =====
package q;

public interface Table {
    class Entry {
        public int n;
    }
}
// ===== file: q/Base.java =====
package q;

public class Base<T> implements Table {
    static class Entry {
        public String n;
    }
}
// ===== file: p/Use.java =====
package p;

import q.Base;
import q.Table.Entry;

class Use {
    Object cache = new Base<String>() {
        int read(Entry e) {
            int k = e.n;
            return k;
        }
    };
}
