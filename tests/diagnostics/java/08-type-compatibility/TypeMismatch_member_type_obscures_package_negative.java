//! tests: J08001 member-type-obscures-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=51b521aa654fd2ab
// ===== file: lib/Outer.java =====
package lib;

public class Outer {
    public interface Inner {}
}
// ===== file: app/Use.java =====
package app;

class Use {
    static class lib {
        static class Outer {
            interface Inner {}
        }
    }

    // In `Use`'s body the member class `lib` obscures the package `lib` (JLS
    // 6.4.2), so `C` implements `Use.lib.Outer.Inner`.
    static class C implements lib.Outer.Inner {}

    static Use.lib.Outer.Inner direct() {
        return new C();
    }
}
