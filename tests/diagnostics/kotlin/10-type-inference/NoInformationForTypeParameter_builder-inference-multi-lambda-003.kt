//! verdict: kotlinc 2.4.20 reject h=b041936f5418c2e4 CANNOT_INFER_PARAMETER_TYPE@19:15
//! tests: K10003 builder-inference-multi-lambda-003
// Supported K2 builder inference uses the ordinary constraint solver.
class Box<T> {
    fun set(item: T) {}
}

class Assembler {
    fun <T> assemble(first: Box<T>.() -> Unit, second: Box<T>.() -> Unit): Box<T> {
        val b = Box<T>()
        b.first()
        b.second()
        return b
    }
}

fun use() {
    val a = Assembler()
    val x = a.assemble({ }, { })
         // ^^^^^^^^^^^^^^^^^^^^ K10003
}
