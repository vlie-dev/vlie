//! expect: none
//! tests: K22005 initialized-subject
//! verdict: kotlinc 2.4.20 accept h=6a051a1abdc7da16
fun named(): Int = when (val x = 1) {
    1 -> x
    else -> 1
}

fun typed(): Int = when (@Suppress("unused") val x: Int = 1) {
    else -> 1
}

fun expression(x: Int): Int = when (x) {
    else -> 1
}
