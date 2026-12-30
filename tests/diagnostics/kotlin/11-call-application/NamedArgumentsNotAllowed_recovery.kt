//! verdict: kotlinc 2.4.20 reject h=99a23b0ae4b20e67 NAMED_ARGUMENTS_NOT_ALLOWED@12:11 INITIALIZER_TYPE_MISMATCH@18:20
//! tests: K11006 recovery
// ===== file: Lib.java =====
package a;
public interface Lib {
    default void f(int a) {}
}
// ===== file: main.kt =====
package a
class Sub : Lib {
    fun g() {
        f(a = 1)
           // ^ K11006
    }
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
