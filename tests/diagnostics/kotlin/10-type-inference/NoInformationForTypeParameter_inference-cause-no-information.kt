//! tests: K10003 inference-cause-no-information
//! verdict: kotlinc 2.4.20 reject h=39181ae1fdaa3bb8 CANNOT_INFER_PARAMETER_TYPE@6:19
fun <T> emptyValue(): T = TODO()

fun test() {
    val unknown = emptyValue()
               // ^^^^^^^^^^^^ K10003
    val known: String = emptyValue()
}
