// ===== file: Calc.java =====
package a;
public interface Calc {
    default int add(int x, int y) { return x + y; }
}
// ===== file: main.kt =====
package a
class Adder : Calc {
    fun g(): Int {
        return add(1, y = 2)
                       // ^ K11006
    }
}
