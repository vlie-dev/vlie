//! tests: K10005 nullable-any-bound-informed-by-argument
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e3a41de1fef2c7ae
fun <T : Any?> echoAny(x: T): T = x
fun <T : Any?> pickAny(): T = TODO()

fun useIt() {
    val a: String? = echoAny(null)
    val b: Int = echoAny(1)
    val c: String = pickAny()
}
