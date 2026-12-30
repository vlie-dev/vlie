//! tests: J08001 supertype-ambiguous-by-type-imports-on-demand
//! verdict: javac 27.0.1.1 reject h=f52db4c41e3151a4 compiler.err.ref.ambiguous@23:20 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@28:16
// ===== file: a/A.java =====
package a;

public class A {
    public interface Item {}
}
// ===== file: b/B.java =====
package b;

public class B {
    public interface Item {}
}
// ===== file: app/Use.java =====
package app;

import a.A.*;
import b.B.*;

// Neither on-demand import shadows the other (JLS 6.4.1), so `Item` is
// ambiguous and `C` implements neither `a.A.Item` nor `b.B.Item`.
class C implements Item {}
                // ^ J06003

class Use {
    static a.A.Item first() {
        return new C();
        //     ^ J08001 supertype-ambiguous-by-type-imports-on-demand
    }
}
