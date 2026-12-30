//! verdict: kotlinc 2.4.20 reject h=8c35372462d8e3e2 NAMED_ARGUMENTS_NOT_ALLOWED@12:12 NAMED_ARGUMENTS_NOT_ALLOWED@12:19
//! tests: K11006 on-java-method-via-interface
// ===== file: Ops.java =====
package a;
public interface Ops {
    default void op(int a, int b) {}
}
// ===== file: main.kt =====
package a
class Impl : Ops {
    fun g() {
        op(a = 1, b = 2)
            // ^ K11006
    }
}
