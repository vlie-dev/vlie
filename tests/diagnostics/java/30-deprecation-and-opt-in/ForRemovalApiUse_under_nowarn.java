//! tests: J30001 mandatory-under-nowarn
//! options: -nowarn
//! verdict: javac 27.0.1.1 accept h=fcaca0af3de4d04e compiler.warn.has.been.deprecated.for.removal@22:12
// javac reports a use of an API deprecated for removal through its
// mandatory warning handler, so `-nowarn` keeps it, and drops the
// `dep-ann` warning of a doc comment's `@deprecated`, which isn't
// mandatory.
// ===== file: p/Old.java =====
package p;

public class Old {
    @Deprecated(forRemoval = true)
    public static void gone() {}
}
// ===== file: q/Use.java =====
package q;

import p.Old;

class Use {
    void run() {
        Old.gone(); //~ J30001
    }

    /** @deprecated */
    void undocumented() {}
}
