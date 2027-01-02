//! expect: none
//! verdict: kotlinc 2.5.0 accept h=cc41f707eb09d229
fun integer(x: Int?): Int = when (1) {
    x -> x.inc()
    else -> 0
}
open class Open(val number: Int)
fun open(a: Open, x: Open?): Int = when (a) {
    x -> x.number
    else -> 0
}
