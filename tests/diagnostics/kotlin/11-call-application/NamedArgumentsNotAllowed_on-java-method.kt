//! verdict: kotlinc 2.4.20 reject h=2d1839fd5ebb7b53 NAMED_ARGUMENTS_NOT_ALLOWED@12:11
//! tests: K11006 on-java-method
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
