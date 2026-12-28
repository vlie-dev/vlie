//! verdict: kotlinc 2.4.20 reject h=7ec6448742ee3a5b INITIALIZER_TYPE_MISMATCH@30:27 INITIALIZER_TYPE_MISMATCH@38:26 INITIALIZER_TYPE_MISMATCH@40:27 INITIALIZER_TYPE_MISMATCH@42:31
// ===== file: p/Base.java =====
package p;

public class Base {
    public int value = 1;
}
// ===== file: p/Derived.java =====
package p;

public class Derived extends Base {
    public static final String value = "x";
}
// ===== file: q/Use.kt =====
package q

import p.Derived

// A subclass's Java static field does not hide an inherited instance field on
// an instance receiver, whether read bare, through `this`, or explicitly.
fun Derived.readBare(): Int = value
fun Derived.readThis(): Int = this.value
fun readExplicit(d: Derived): Int = d.value
fun readStatic(): String? = Derived.value

class Sub : Derived() {
    fun readBare(): Int = value
    fun readThis(): Int = this.value
    fun readBareWrong() {
        val wrong: String = value
//                          ^^^^^ K08001
    }
}

// Near misses: the static qualifier still reads Derived's static field, while
// instance reads have Base.value's type rather than Derived.value's.
fun Derived.nearMisses(d: Derived) {
    val staticWrong: Int = Derived.value
//                         ^^^^^^^^^^^^^ K08001
    val bareWrong: String = value
//                          ^^^^^ K08001
    val explicitWrong: String = d.value
//                              ^^^^^^^ K08001
}
