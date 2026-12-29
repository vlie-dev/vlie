//! tests: K10006 infer-scope-functions
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=75a32b2ae80601ee
// User-defined scope-function equivalents to test receiver-lambda type inference.

fun <T, R> T.myLet(block: (T) -> R): R = block(this)
fun <T> T.myAlso(block: (T) -> Unit): T { block(this); return this }
fun <T, R> T.myRun(block: T.() -> R): R = this.block()
fun <T> T.myApply(block: T.() -> Unit): T { this.block(); return this }

fun useLet(s: String): Int {
    return s.myLet { it.length }
}

fun useAlso(s: String): String {
    return s.myAlso { println(it.length) }
}

fun useRun(s: String): Int {
    return s.myRun { length }
}

fun useApply(s: String): String {
    return s.myApply { println(length) }
          }
