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
