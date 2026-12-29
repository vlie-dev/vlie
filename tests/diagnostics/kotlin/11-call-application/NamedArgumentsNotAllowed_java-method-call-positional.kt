//! verdict: kotlinc 2.4.20 accept h=7ed96b8d5919e08d
//! tests: K11006 java-method-call-positional
//! expect: none
// ===== file: Lib.java =====
package a;
public interface Lib {
    default void f(int a) {}
}
// ===== file: main.kt =====
package a
class Sub : Lib {
    fun g() {
        f(1)
    }
}
