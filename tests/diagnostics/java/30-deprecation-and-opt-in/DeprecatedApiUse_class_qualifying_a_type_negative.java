//! tests: J30002 class-qualifying-a-type-exempt
//! expect: none
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=c0dff30bffd1f728
// A deprecated class qualifying a type inside its own outermost class and
// inside a deprecated declaration, and a class that isn't deprecated
// qualifying a nested one.
// ===== file: p/Old.java =====
package p;

@Deprecated
public class Old {
    public static class Inner {}

    Old.Inner own;
}
// ===== file: p/Fresh.java =====
package p;

public class Fresh {
    public static class Inner {}
}
// ===== file: q/U.java =====
package q;

import p.Fresh;
import p.Old;

class U {
    Fresh.Inner fresh;

    @Deprecated
    Old.Inner inside;
}
