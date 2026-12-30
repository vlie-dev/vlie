//! expect: none
//! verdict: kotlinc 2.4.20 accept h=85677058fcf72237
//! tests: K10003 anonymous-object-inference-003
// Supported K2 builder inference uses the ordinary constraint solver.
open class Base

class Box<T> {
    fun set(item: T) {}
}

class Assembler {
    fun <T> assemble(block: Box<T>.() -> Unit): Box<T> {
        val b = Box<T>()
        b.block()
        return b
    }
}

fun use() {
    val a = Assembler()
    val result = a.assemble {
        set(object : Base() {})
    }
}
