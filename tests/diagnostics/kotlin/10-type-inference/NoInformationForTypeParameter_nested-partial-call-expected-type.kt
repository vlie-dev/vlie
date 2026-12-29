//! tests: K10003 nested-partial-call-unconstrained
//! tests: K10003 nested-unknown-recovery
//! verdict: kotlinc 2.4.20 reject h=f87b650da7b0302b CANNOT_INFER_PARAMETER_TYPE@16:5 CANNOT_INFER_PARAMETER_TYPE@16:13 CANNOT_INFER_PARAMETER_TYPE@19:5 CANNOT_INFER_PARAMETER_TYPE@19:8 CANNOT_INFER_PARAMETER_TYPE@22:5 CANNOT_INFER_PARAMETER_TYPE@22:13 UNRESOLVED_REFERENCE@22:19
//! tests: K10003 nested-partial-call-expected-type
//! tests: K10003 nested-partial-call-unknown-child
class Box<T>

fun <T> emptyBox(): Box<T> = Box()
fun <T> boxOf(x: T): Box<T> = Box()
fun <T> emptyValue(): T = TODO()

fun <U> consume(b: Box<U>) {}
fun <U> id(x: U): U = x

fun test() {
    consume(emptyBox())
 // ^^^^^^^^^^^^^^^^^^^ K10003 nested-partial-call-unconstrained
 //         ^^^^^^^^^^ K10003 nested-partial-call-unconstrained
    id(emptyValue())
 // ^^^^^^^^^^^^^^^^ K10003 nested-partial-call-unconstrained
 //    ^^^^^^^^^^^^ K10003 nested-partial-call-unconstrained
    consume(boxOf(missing)) //~ K06004
    val known: String = id(emptyValue())
}
