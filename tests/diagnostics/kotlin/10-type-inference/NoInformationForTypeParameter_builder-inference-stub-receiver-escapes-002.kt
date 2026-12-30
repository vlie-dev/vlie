//! verdict: kotlinc 2.4.20 reject h=2387ec105009baef CANNOT_INFER_PARAMETER_TYPE@15:18
//! tests: K10003 builder-inference-stub-receiver-escapes-002
// Supported K2 builder inference uses the ordinary constraint solver.
class Box<T> {
    fun set(item: T) {}
    fun get(): T = TODO()
}

fun <T> build(block: Box<T>.() -> T): T {
    val b = Box<T>()
    return b.block()
}

fun use() {
    val result = build {
              // ^^^^^^^ K10003
        get()
    }
}
