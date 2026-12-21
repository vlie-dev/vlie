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
