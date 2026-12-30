//! verdict: kotlinc 2.4.20 reject h=4141a9adc8b0e152 CANNOT_INFER_PARAMETER_TYPE@23:13
//! tests: K10003 builder-inference-multi-lambda-004
// Supported K2 builder inference uses the ordinary constraint solver.
class Box<T> {
    fun set(item: T) {}
}

fun <T> build4(
    a: Box<T>.() -> Unit,
    b: Box<T>.() -> Unit,
    c: Box<T>.() -> Unit,
    d: Box<T>.() -> Unit,
): Box<T> {
    val box = Box<T>()
    box.a()
    box.b()
    box.c()
    box.d()
    return box
}

fun use() {
    val x = build4({ }, { }, { }, { })
         // ^^^^^^^^^^^^^^^^^^^^^^^^^^ K10003
}
