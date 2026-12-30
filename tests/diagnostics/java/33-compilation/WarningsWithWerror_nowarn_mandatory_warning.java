//! tests: J33002 a-mandatory-warning-under-nowarn
//! xlint: deprecation rawtypes
//! options: -Werror -nowarn
//! compilation: J33002
//! verdict: javac 27.0.1.1 reject h=cae1575b8dc857af compiler.err.warnings.and.werror@0:0 compiler.warn.has.been.deprecated@24:12
// A deprecation warning is mandatory, so `-nowarn` keeps it and `-Werror`
// fails on it, while the raw type's warning is dropped.
// ===== file: p/Old.java =====
package p;

public class Old {
    @Deprecated
    public static void gone() {}
}
// ===== file: p/Use.java =====
package p;

import java.util.List;

class Use {
    List l;

    void run() {
        Old.gone(); //~ J30002
    }
}
