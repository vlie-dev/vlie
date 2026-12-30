//! verdict: kotlinc 2.4.20 reject h=3739cfb1714ccd2e CANNOT_INFER_PARAMETER_TYPE@14:5 CANNOT_INFER_PARAMETER_TYPE@18:5 CANNOT_INFER_PARAMETER_TYPE@24:9
//! tests: K10003 discarded-unconstrained-builder-call
class Box<T> {
    fun set(item: T) {}
}

fun <T> build(block: Box<T>.() -> Unit): Box<T> {
    val b = Box<T>()
    b.block()
    return b
}

fun tail() {
    build { } //~ K10003
}

fun earlier() {
    build { } //~ K10003
    println("done")
}

fun local() {
    fun nested() {
        build { } //~ K10003
    }
    nested()
}
