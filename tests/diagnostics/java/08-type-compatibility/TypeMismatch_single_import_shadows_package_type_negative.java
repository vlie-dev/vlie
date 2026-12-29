//! tests: J08001 single-import-shadows-package-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=87be4543d0304159
// ===== file: lib/Outer.java =====
package lib;

public class Outer {
    public interface Inner {
        default void fromLib() {}
    }
}
// ===== file: app/Outer.java =====
package app;

public class Outer {
    public interface Inner {}
}
// ===== file: app/Use.java =====
package app;

import lib.Outer;

// The single-type import shadows the `app.Outer` another compilation unit of
// the package declares (JLS 6.4.1), so `C` implements `lib.Outer.Inner`.
class C implements Outer.Inner {}

class Use {
    static lib.Outer.Inner up() {
        C c = new C();
        c.fromLib();
        return c;
    }
}
