//! tests: J08001 inherited-member-type-by-type-import-on-demand
//! verdict: javac 27.0.1.1 reject h=d2cdce38063333d5 compiler.err.cant.resolve(-,kindname.class)@18:20 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@23:16
// ===== file: p/S.java =====
package p;

public class S {
    public interface I {}
}
// ===== file: p/A.java =====
package p;

import p.A.*;

public class A extends S {}

// `import p.A.*;` brings in only the member types `A` declares, never the `I`
// it inherits from `S` (JLS 7.5.2), so `B` implements no `S.I`.
class B implements I {}
                // ^ J06007

class U {
    static S.I direct() {
        return new B();
        //     ^ J08001 inherited-member-type-by-type-import-on-demand
    }
}
