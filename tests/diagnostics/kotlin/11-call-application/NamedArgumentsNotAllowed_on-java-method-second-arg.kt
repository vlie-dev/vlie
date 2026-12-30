//! verdict: kotlinc 2.4.20 reject h=5c102bfb99a48e24 NAMED_ARGUMENTS_NOT_ALLOWED@12:23
//! tests: K11006 on-java-method-second-arg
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
