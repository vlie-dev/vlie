//! verdict: kotlinc 2.4.20 reject h=1e3060435397876d INITIALIZER_TYPE_MISMATCH@24:20
//! tests: K10003 postponed-value-usage-recovery
// Supported K2 builder inference uses the ordinary constraint solver.
class Box<T> {
    fun set(item: T) {}
    fun get(): T = TODO()
}

fun leak(x: Any?) {}

fun <T> build(block: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.block()
    return b
}

fun use() {
    val result = build {
        leak(get())
    }
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
