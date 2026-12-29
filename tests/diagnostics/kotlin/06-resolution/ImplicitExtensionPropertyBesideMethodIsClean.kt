//! expect: none
//! verdict: kotlinc 2.4.20 accept h=059e9010e3570c95
// ===== file: Bean.java =====
public class Bean {
    public String getLabel() { return ""; }
    public int label() { return 1; }
    public int extra() { return 2; }
    public int count() { return 3; }
}
// ===== file: Use.kt =====
val Bean.extra: String get() = ""

fun Bean.read() {
    val property: String? = label
    val method: Int = label()
    val extension: String = extra
    val otherMethod: Int = extra()
    println("$property $method $extension $otherMethod")
}

class Outer {
    val count: String = ""
    inner class Inner : Bean() {
        fun read() {
            val value: String = count
            val method: Int = count()
            println("$value $method")
        }
    }
}
