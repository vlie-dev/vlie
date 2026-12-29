//! tests: J30002 class-qualifying-a-type
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=e8f2317a446d0973 compiler.warn.has.been.deprecated@21:5 compiler.warn.has.been.deprecated@24:12 compiler.warn.has.been.deprecated@26:24 compiler.warn.has.been.deprecated@28:22
// A deprecated class qualifying the nested class a type names, in a field,
// a parameter, a creation and a cast, and qualified by its package.
// ===== file: p/Old.java =====
package p;

@Deprecated
public class Old {
    public static class Inner {
        public Inner() {}
    }
}
// ===== file: q/U.java =====
package q;

import p.Old;

class U {
    Old.Inner field;
    //~^ J30002 class-qualifying-a-type

    void m(Old.Inner param) {
    //~^ J30002 class-qualifying-a-type
        Object o = new Old.Inner();
        //~^ J30002 class-qualifying-a-type
        Object c = (p.Old.Inner) o;
        //~^ J30002 class-qualifying-a-type
    }
}
