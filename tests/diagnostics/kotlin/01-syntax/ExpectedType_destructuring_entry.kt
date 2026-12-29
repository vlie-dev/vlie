//! verdict: kotlinc 2.4.20 reject h=be77441d41560846 SYNTAX@3:13 SYNTAX@3:13 INITIALIZER_TYPE_MISMATCH@7:26
fun f(p: Pair<Int, Int>) {
    val (a: , b) = p
//~^ K01010 destructuring-entry
}

fun after() { val x: Int = "" }
//~^ K08001
