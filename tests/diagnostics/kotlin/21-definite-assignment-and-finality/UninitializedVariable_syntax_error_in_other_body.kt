//! at: K01022@7:1 K01022@23:20
//! verdict: kotlinc 2.4.20 reject h=098cdf9d56ac4b1b SYNTAX@6:23 VAL_REASSIGNMENT@11:5 UNINITIALIZED_VARIABLE@17:13 SYNTAX@23:20 VAL_REASSIGNMENT@24:5 UNINITIALIZED_VARIABLE@27:13
// A syntax error in one function hides no assignment error of another, nor of
// the body that holds it.
fun broken() {
    val pending: Int =
}

fun reassigned() {
    val count = 1
    count = 2
//  ^ K21002 syntax-error-in-other-body
}

fun uninitialized() {
    val total: Int
    println(total)
//          ^ K21001 syntax-error-in-other-body
}

fun sameBody() {
    val limit = 1
    println(limit +)
    limit = 2
//  ^ K21002 syntax-error-in-same-body
    val size: Int
    println(size)
//          ^ K21001 syntax-error-in-same-body
}
