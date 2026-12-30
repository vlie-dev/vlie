//! verdict: kotlinc 2.5.0 reject h=17f6f38aa44a467c CANNOT_INFER_PARAMETER_TYPE@19:5
//! tests: K10003 multiple-builder-lambdas-builder-inference-multi-lambda-003

// A single builder-shaped lambda argument in a discarded-result call
// participates in ordinary constraint solving. The empty lambda and the
// lack of an expected result type leave T unconstrained, so the call
// reports missing type information.
class Box<T> {
    fun set(item: T) {}
}

fun <T> build(block: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.block()
    return b
}

fun use() {
    build { } //~ K10003
}
