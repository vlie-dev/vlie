//! tests: K10003 postponed-atom-failed-suspension
//! verdict: kotlinc 2.4.20 reject h=382057be2f4dddc2 CANNOT_INFER_PARAMETER_TYPE@6:18 CANNOT_INFER_PARAMETER_TYPE@6:24 ARGUMENT_TYPE_MISMATCH@6:39 CANNOT_INFER_PARAMETER_TYPE@6:42
fun <T, U> constrained(a: MutableList<T>, b: MutableList<T>, f: (U) -> Int): List<U> = emptyList()
fun <U> outer(xs: List<U>): U = xs.first()
fun test(a: MutableList<String>, b: MutableList<Int>) {
    val result = outer(constrained(a, b) { 0 })
    //~^ K10003
}
