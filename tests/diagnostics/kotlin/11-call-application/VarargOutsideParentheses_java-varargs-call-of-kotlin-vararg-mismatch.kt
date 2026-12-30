//! verdict: kotlinc 2.4.20 accept h=56cc2ca3bd0bdf89
//! tests: K11011 java-varargs-call-of-kotlin-vararg-mismatch
// ===== file: k/Util.kt =====
package k

fun vs(vararg xs: Int) {}
// ===== file: Use.java =====
// A Kotlin `vararg` function, read through its Java projection, takes
// variable-arity arguments as a Java variable-arity method does.
class Use {
    void varargs() {
        k.UtilKt.vs("a", "b"); //~ J11004 same-for-every-declaration-origin
        k.UtilKt.vs(1, 2);
    }
}
