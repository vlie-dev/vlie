//! verdict: kotlinc 2.4.20 reject h=cf6ee8df008eb37c CANNOT_INFER_PARAMETER_TYPE@15:17 CANNOT_INFER_PARAMETER_TYPE@15:31 CANNOT_INFER_PARAMETER_TYPE@15:35 CANNOT_INFER_PARAMETER_TYPE@19:13 CANNOT_INFER_PARAMETER_TYPE@19:17 CANNOT_INFER_PARAMETER_TYPE@22:17 CANNOT_INFER_PARAMETER_TYPE@22:19 CANNOT_INFER_PARAMETER_TYPE@25:5 CANNOT_INFER_PARAMETER_TYPE@25:23
object Bag {
    operator fun <T> get(vararg values: T): List<T> = values.toList()
    operator fun <T> plus(value: T): List<T> = listOf(value)
}

object WriteBagUnbounded {
    operator fun <T> set(index: T, value: Int) {}
}

fun <T> Bag.wrapUnbounded(values: List<T>): List<T> = values
fun <T> emptyValue(): T = TODO()

fun test() {
    val a = Bag.wrapUnbounded(Bag[emptyValue()])
 //         ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ K10003 nested-partial-call-unconstrained
 //                           ^^^^^^^^^^^^^^^^^ K10003 nested-partial-call-unconstrained
 //                               ^^^^^^^^^^^^ K10003 nested-partial-call-unconstrained
    val b = Bag[emptyValue()]
 //         ^^^^^^^^^^^^^^^^^ K10003 nested-partial-call-unconstrained
 //             ^^^^^^^^^^^^ K10003 nested-partial-call-unconstrained
    val c = Bag + emptyValue()
 //         ^^^^^^^^^^^^^^^^^^ K10003 nested-partial-call-unconstrained
 //               ^^^^^^^^^^^^ K10003 nested-partial-call-unconstrained
    WriteBagUnbounded[emptyValue()] = 1
 // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ K10003 nested-partial-call-unconstrained
 //                   ^^^^^^^^^^^^ K10003 nested-partial-call-unconstrained
}
