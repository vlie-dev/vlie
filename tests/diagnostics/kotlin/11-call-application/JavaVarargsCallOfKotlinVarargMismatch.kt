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
