//! tests: J30002 field-hidden-by-an-inaccessible-field
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=f0aed291cfcde8ce compiler.warn.has.been.deprecated@25:20
// With no field hiding it, the deprecated field a class inherits is the
// one a simple name resolves to, ahead of the enclosing class's field of
// the same name (JLS 15.11).
// ===== file: p/Base.java =====
package p;

public class Base {
    /** @deprecated declare your own. */
    @Deprecated
    protected String logger = "base";
}
// ===== file: q/Outer.java =====
package q;

import p.Base;

class Outer {
    private static final String logger = "outer";

    static final class Inner extends Base {
        String name() {
            return logger;
            //~^ J30002 field-hidden-by-an-inaccessible-field
        }
    }
}
