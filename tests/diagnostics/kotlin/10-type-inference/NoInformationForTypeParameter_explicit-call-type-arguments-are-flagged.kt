//! verdict: kotlinc 2.4.20 reject h=546b9c7c963f0244 INITIALIZER_TYPE_MISMATCH@6:21 INITIALIZER_TYPE_MISMATCH@13:21
//! tests: K10003 explicit-call-type-arguments-are-flagged
fun <T> one(value: T): T = value

fun written() {
    val number: Int = one<String>("a")
                   // ^^^^^^^^^^^^^^^^ K08001 the-written-type-argument-decides-the-result
}

class Box<T>(val value: T)

fun writtenOnConstruction() {
    val number: Int = Box<String>("a").value
                   // ^^^^^^^^^^^^^^^^^^^^^^ K08001 a-construction-has-its-written-type-arguments
}
