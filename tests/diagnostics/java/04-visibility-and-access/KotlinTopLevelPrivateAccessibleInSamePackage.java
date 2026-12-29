//! kotlin-module-name: repro
//! expect: none
//! verdict: javac 27.0.1.1 accept h=5bfcf05909a7d17a
// ===== file: repro/PrivateTypes.kt =====
package repro

private enum class V2 { A }

private class Helper {
    fun value(): Int = 1
}
// ===== file: repro/Use.java =====
package repro;

public class Use {
    public Object usePrivateEnum() {
        return V2.A;
    }

    public int usePrivateClass() {
        return new Helper().value();
    }
}
