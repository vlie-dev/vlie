//! tests: J08001 type-obscures-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=42322f0d11981484
// ===== file: lib/Outer.java =====
package lib;

public class Outer {
    public interface Inner {}
}
// ===== file: app/lib.java =====
package app;

public class lib {
    public static class Outer {
        public interface Inner {}
    }
}
// ===== file: app/Use.java =====
package app;

// `lib` names the class `app.lib`, which obscures the package `lib` (JLS
// 6.4.2), so `C` implements `app.lib.Outer.Inner`.
class C implements lib.Outer.Inner {}

class Use {
    static app.lib.Outer.Inner direct() {
        return new C();
    }
}
