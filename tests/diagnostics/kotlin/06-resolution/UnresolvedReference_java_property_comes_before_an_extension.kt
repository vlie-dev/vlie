//! tests: K06004 java-property-comes-before-an-extension
//! verdict: kotlinc 2.4.20 reject h=96a5d8df2c2d9d95 INITIALIZER_TYPE_MISMATCH@25:16 INITIALIZER_TYPE_MISMATCH@33:20
// ===== file: p/Bean.java =====
package p;

public class Bean {
    private String name;
    public String getName() { return name; }
    public void setName(String n) { name = n; }
    private String hidden;
}
// ===== file: q/Use.kt =====
package q

import p.Bean

var Bean.name: Int
    get() = 1
    set(value) {}
val Bean.hidden: Int get() = 1

// The accessors are members, so they come before the extension. The hidden
// field with no accessor doesn't.
fun direct(r: Bean) {
    val i: Int = r.name
//               ^^^^^^ K08001
    val s: String? = r.name
    val h: Int = r.hidden
}

fun implicit(r: Bean) {
    r.apply {
        val i: Int = name
//                   ^^^^ K08001
        val s: String? = name
        val h: Int = hidden
    }
}
