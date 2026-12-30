//! verdict: kotlinc 2.4.20 reject h=38f2478dec66bf92 CANNOT_INFER_PARAMETER_TYPE@17:13
//! tests: K10003 builder-inference-multi-lambda-002
// Supported K2 builder inference uses the ordinary constraint solver.
class Box<T> {
    fun set(item: T) {}
}

fun <T> build3(a: Box<T>.() -> Unit, b: Box<T>.() -> Unit, c: Box<T>.() -> Unit): Box<T> {
    val box = Box<T>()
    box.a()
    box.b()
    box.c()
    return box
}

fun use() {
    val x = build3({ }, { }, { })
         // ^^^^^^^^^^^^^^^^^^^^^ K10003
}
