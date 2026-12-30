//! tests: J30002 field-hidden-by-an-inaccessible-field
//! expect: none
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=04ef666c0e80f628
// A superclass's private field hides the deprecated field of the same name
// its own superclass declares, so a subclass inherits neither, and a
// simple name resolves to the enclosing class's field, as javac's
// `Resolve.findField` stops at the private field with an access error and
// looks in the enclosing class next (JLS 8.3, 15.11).
// ===== file: p/Base.java =====
package p;

public class Base {
    /** @deprecated declare your own. */
    @Deprecated
    protected String logger = "base";
}
// ===== file: p/Mid.java =====
package p;

public class Mid extends Base {
    private static final String logger = "mid";
}
// ===== file: q/Outer.java =====
package q;

import p.Mid;

class Outer {
    private static final String logger = "outer";

    static final class Inner extends Mid {
        String name() {
            return logger;
        }

        final class Task {
            String name() {
                return logger;
            }
        }
    }
}
