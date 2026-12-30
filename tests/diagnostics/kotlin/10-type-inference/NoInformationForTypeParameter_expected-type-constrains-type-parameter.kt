//! verdict: kotlinc 2.5.0 accept h=34be32b496912f54
//! tests: K10003 expected-type-constrains-type-parameter
//! expect: none
fun <T> pick(): T = TODO()

fun useItTyped(): Int {
    val x: Int = pick()
    return x
}
