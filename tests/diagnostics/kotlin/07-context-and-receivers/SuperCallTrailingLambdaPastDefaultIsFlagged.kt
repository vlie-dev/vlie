//! verdict: kotlinc 2.4.20 reject h=8da911f512c55e9b SUPER_CALL_WITH_DEFAULT_PARAMETERS@5:15
open class Base { open fun f(x: Int, y: Int = 2, block: () -> Unit) {} }
class D : Base() {
    fun run() {
        super.f(1) {}
//            ^ K13012
    }
}
