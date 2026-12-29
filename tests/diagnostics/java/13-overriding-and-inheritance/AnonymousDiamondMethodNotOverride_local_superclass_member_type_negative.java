//! tests: J13020 inaccessible-member-type-in-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9ab1258012cc606b
// A class that extends a local class inherits, through it, the public member
// type of a superclass in another package, so `Inner` in the body is that
// type and not the same-named class of the using package. This holds for a
// local subclass, an anonymous class and a diamond anonymous class.
// ===== file: q/Base.java =====
package q;

public class Base<T> {
    public static class Inner {
        public int n;
    }
}
// ===== file: p/Use.java =====
package p;

import q.Base;

class Inner {
    String n;
}

class Use {
    void use() {
        class L extends Base<String> {
        }
        class G<T> extends Base<T> {
        }
        class M extends L {
            int read(Inner i) {
                int k = i.n;
                return k;
            }
        }
        Object a = new L() {
            int read(Inner i) {
                int k = i.n;
                return k;
            }
        };
        Object b = new G<>() {
            private int read(Inner i) {
                int k = i.n;
                return k;
            }
        };
    }
}
