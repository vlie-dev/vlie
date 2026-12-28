//! tests: K13003 same-package-member
//! tests: K13005 package-private-implemented
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=98e94bb37ccfe42a
// ===== file: p/Base.java =====
package p;

public abstract class Base {
    abstract void hidden();

    void open() {}
}
// ===== file: p/Middle.java =====
package p;

public class Middle extends Base {
    void hidden() {}
}
// ===== file: p/Use.kt =====
package p

class Reimplemented : Middle() {
    override fun open() {}
}
