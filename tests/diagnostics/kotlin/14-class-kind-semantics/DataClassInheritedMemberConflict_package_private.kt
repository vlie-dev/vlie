//! tests: K14033 package-private-member
//! expect: none
// ===== file: p/Base.java =====
package p;

public class Base {
    final int component1() { return 0; }
}
// ===== file: q/Use.kt =====
package q

data class D(val x: Int) : p.Base()
