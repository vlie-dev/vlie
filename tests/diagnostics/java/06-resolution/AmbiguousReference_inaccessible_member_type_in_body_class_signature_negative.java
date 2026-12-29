//! tests: J06003 inherited-member-types-in-body-class-signature
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b026a766a5dabfed
// A local class inherits only the member types its package can access, so the
// package-private `Both` of a superclass in another package is not a second
// candidate for `Both` beside the public one of an interface.
// ===== file: q/PkgOnly.java =====
package q;

public class PkgOnly<T> {
    static class Both {
        String n;
    }
}
// ===== file: q/I2.java =====
package q;

public interface I2 {
    class Both {
        public int n;
    }
}
// ===== file: p/Use.java =====
package p;

import q.I2;
import q.PkgOnly;

class Use {
    void use() {
        class Amb extends PkgOnly<String> implements I2 {
            int g(Both b) {
                return b.n;
            }
        }
    }
}
