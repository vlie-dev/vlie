//! verdict: kotlinc 2.4.20 reject h=b46d9f83bc3abbe7 CANNOT_INFER_PARAMETER_TYPE@19:5
//! tests: K10003 multiple-builder-lambdas-builder-inference-multi-lambda-003
//! expect: none
// A single builder-shaped lambda argument used as a bare, discarded-result
// call (no expected-type context at all). The multi-lambda restriction is
// about *counting* builder-shaped lambda arguments, so a single one must
// never fire it, regardless of whether an expected-type context is present.
class Box<T> {
    fun set(item: T) {}
}

fun <T> build(block: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.block()
    return b
}

fun use() {
    build { }
}
