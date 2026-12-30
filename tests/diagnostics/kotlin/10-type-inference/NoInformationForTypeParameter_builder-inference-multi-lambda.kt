//! verdict: kotlinc 2.4.20 reject h=67b7f24f069658a0 CANNOT_INFER_PARAMETER_TYPE@16:13
//! tests: K10003 builder-inference-multi-lambda
// Supported K2 builder inference uses the ordinary constraint solver.
class Box<T> {
    fun set(item: T) {}
}

fun <T> build(first: Box<T>.() -> Unit, second: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.first()
    b.second()
    return b
}

fun use() {
    val x = build({ }, { })
         // ^^^^^^^^^^^^^^^ K10003
}
