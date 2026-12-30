//! verdict: kotlinc 2.4.20 reject h=939908b3561f4dd9 CANNOT_INFER_PARAMETER_TYPE@19:13
//! tests: K10003 builder-inference-multi-lambda-002
// Two lambda arguments, but only one is builder-shaped for the call's type
// parameter — the second is an ordinary no-receiver callback. The
// multi-lambda restriction must not fire: kotlinc counts *builder-shaped*
// lambda arguments, not lambda arguments in general.
class Box<T> {
    fun set(item: T) {}
}

fun <T> build(first: Box<T>.() -> Unit, onDone: () -> Unit): Box<T> {
    val b = Box<T>()
    b.first()
    onDone()
    return b
}

fun use() {
    val x = build({ }, { })
         // ^^^^^^^^^^^^^^^ K10003
}
