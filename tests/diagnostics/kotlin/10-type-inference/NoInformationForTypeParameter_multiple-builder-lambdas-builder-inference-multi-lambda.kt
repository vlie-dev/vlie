//! verdict: kotlinc 2.4.20 accept h=92b8dde42aeca886
//! tests: K10003 multiple-builder-lambdas-builder-inference-multi-lambda
//! expect: none
// Ordinary, valid builder inference: a single builder-shaped lambda argument
// whose type parameter is resolved from an expected-type context (a declared
// val type). The single-lambda idiom this restriction exists to protect must
// stay completely clean.
class Box<T> {
    fun set(item: T) {}
}

fun <T> build(block: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.block()
    return b
}

fun use() {
    val result: Box<String> = build { set("x") }
}
