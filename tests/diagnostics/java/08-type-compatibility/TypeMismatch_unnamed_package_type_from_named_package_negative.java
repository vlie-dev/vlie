//! tests: J08001 unnamed-package-type-from-named-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f39f2ea7b1b63dde
// ===== file: Outer.java =====
public class Outer {
    public interface Inner {}
}
// ===== file: app/Outer.java =====
package app;

public class Outer {
    public interface Inner {}
}
// ===== file: app/Use.java =====
package app;

// A file in a named package never sees a type of the unnamed package (JLS
// 7.4.2), so `Outer` is `app.Outer` and `C` implements `app.Outer.Inner`.
class C implements Outer.Inner {}

class Use {
    static app.Outer.Inner direct() {
        return new C();
    }
}
