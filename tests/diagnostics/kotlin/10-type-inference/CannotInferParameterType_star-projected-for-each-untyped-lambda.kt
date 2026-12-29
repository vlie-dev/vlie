//! verdict: kotlinc 2.4.20 reject h=cf8b1073e14b9048 INITIALIZER_TYPE_MISMATCH@10:20 UNSAFE_CALL@12:14 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@18:15
//! tests: K10006 star-projected-for-each-untyped-lambda
// Near misses for star-projected List forEach: the lambda parameter is typed
// Any? (not Any or Error), so assigning it to Int reports K08001 and calling a
// non-nullable member such as equals reports K12004; an untyped lambda with no
// target type still reports K10006.

fun List<*>.p() {
    this.forEach { value ->
        val n: Int = value
//                   ^^^^^ K08001
        value.equals(null)
//      ^^^^^ K12004
    }
}

fun untypedLambda() {
    val f = { value -> value.hashCode() }
//            ^^^^^ K10006
}
