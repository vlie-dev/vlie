//! verdict: kotlinc 2.4.20 reject h=5d1323fd36d9b3a7 INITIALIZER_TYPE_MISMATCH@23:20
//! tests: K10003 anonymous-object-inference-recovery
// Supported K2 builder inference uses the ordinary constraint solver.
open class Base

class Box<T> {
    fun set(item: T) {}
}

fun <T> build(block: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.block()
    return b
}

fun use() {
    val result = build {
        set(object : Base() {})
    }
}

fun recoveredDeclaration() {
    val later: Int = "text" //~ K08001
}
