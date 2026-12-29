//! verdict: kotlinc 2.4.20 reject h=b1bfa75f8a53f843 CANNOT_INFER_PARAMETER_TYPE@13:5 CANNOT_INFER_PARAMETER_TYPE@13:10
//! tests: K10003 invoked-value-unconstrained
// An `invoke` with a type parameter of its own takes a box of anything, so
// neither call says what `box()` is a box of.
class Box<T>
fun <T> box(): Box<T> = Box()

class AnySink {
    operator fun <U> invoke(k: Box<U>) {}
}

fun send(sink: AnySink) {
    sink(box())
 // ^^^^^^^^^^^ K10003 invoked-value-unconstrained
 //      ^^^^^ K10003 invoked-value-unconstrained
}
